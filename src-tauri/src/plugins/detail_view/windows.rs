use super::{Bounds, PluginHost, Result};
use crate::error::AppError;
use crate::plugins::{blocking, cancelled, package, scoped, storage_error};
use mijia_plugin_contract::{detail, package::read_member};
use serde_json::{json, Value};
use std::{cell::{Cell, RefCell}, collections::BTreeMap, io::Cursor, time::{Duration, Instant}};
use tauri::{Emitter, Manager, WebviewWindow};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{core::{Interface, HSTRING, PCWSTR}, Win32::{Foundation::{HWND, RECT}, UI::Shell::SHCreateMemStream}};

const ORIGIN: &str = "https://mijia-detail.invalid";
const MAX_MESSAGE: usize = 32 * 1024;
const WRAPPER_SCRIPT: &str = include_str!("wrapper.js");
const RESTRICT_GUEST: &str = r#"
if (window !== window.top) {
 for (const key of ['RTCPeerConnection','webkitRTCPeerConnection','RTCIceGatherer',
   'RTCDataChannel','WebTransport','WebSocket','EventSource','BroadcastChannel',
   'SharedWorker','Worker','indexedDB','caches']) {
   Object.defineProperty(window, key, {value:undefined,configurable:false,writable:false});
 }
 // The guest uses a browser MessagePort. Native web messaging belongs to the wrapper.
 Object.defineProperty(window,'chrome',{value:undefined,configurable:false,writable:false});
}
"#;

thread_local! {
    static VIEW: RefCell<Option<Viewer>> = const { RefCell::new(None) };
    static REQUEST: Cell<Option<Uuid>> = const { Cell::new(None) };
}

struct Viewer {
    id: Uuid,
    controller: ICoreWebView2Controller,
    core: ICoreWebView2,
    cancel: CancellationToken,
}
impl Drop for Viewer {
    fn drop(&mut self) {
        self.cancel.cancel();
        let _ = unsafe { self.controller.Close() };
    }
}

fn unavailable() -> AppError {
    AppError::new("pluginDetailUnavailable", "无法打开独立详情页。", false)
}
fn browser_error(_: windows::core::Error) -> AppError { unavailable() }
fn bounds_rect(bounds: Bounds, scale: f64) -> Result<RECT> {
    let Bounds {left, top, width, height} = bounds;
    if [left, top, width, height].iter().any(|x| !x.is_finite() || *x < 0.0 || *x > 16_384.0)
        || !scale.is_finite() || !(0.5..=8.0).contains(&scale) {
        return Err(unavailable());
    }
    Ok(RECT {
        left: (left * scale).round() as i32, top: (top * scale).round() as i32,
        right: ((left + width) * scale).round() as i32,
        bottom: ((top + height) * scale).round() as i32,
    })
}

pub(super) async fn open(
    window: WebviewWindow, host: &PluginHost, session: Uuid, id: Uuid, view: Uuid, bounds: Bounds,
) -> Result<bool> {
    let (spec, source, cancel) = {
        let mut inner = host.state()?;
        let (page, store) = scoped(&mut inner, session)?;
        let endpoint = page.endpoints.get(&id).ok_or_else(cancelled)?;
        let source = store.slot(&endpoint.plugin_id).filter(|s| s.enabled && s.current.digest() == endpoint.digest)
            .ok_or_else(cancelled)?.current.clone();
        let Some(spec) = store.manifest(&endpoint.plugin_id).and_then(|m|
            m.extensions.views.get(&endpoint.model_id)).and_then(|v| v.detail_page.as_ref()) else {
            return Ok(false);
        };
        (spec.clone(), source, endpoint.cancel.child_token())
    };
    let _permit = host.workers.acquire().await.map_err(|_| cancelled())?;
    let root = host.root.clone();
    let assets = blocking(move || {
        let bytes = package::verified_bytes(&root, &source)?;
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes.as_slice())).map_err(|_| storage_error())?;
        let mut files = BTreeMap::new();
        for path in spec.files {
            let bytes = read_member(&mut zip, &path, detail::MAX_FILE).map_err(|_| storage_error())?;
            files.insert(path, bytes);
        }
        Ok((spec.entry, files))
    }).await?;
    drop(_permit);
    if cancel.is_cancelled() { return Ok(false); }
    let folder = window.path().app_local_data_dir().map_err(|_| unavailable())?.join("detail-webview");
    let rect = bounds_rect(bounds, window.scale_factor().map_err(|_| unavailable())?)?;
    let parent = window.hwnd().map_err(|_| unavailable())?.0 as isize;
    let native_window = window.clone();
    let cancel_pending = cancel.clone();
    let (done, result) = tokio::sync::oneshot::channel();
    window.run_on_main_thread(move || {
        REQUEST.set(Some(view));
        VIEW.with(|slot| { slot.borrow_mut().take(); });
        let result = unsafe { create(&native_window, HWND(parent as *mut _), view, rect, folder, assets, cancel_pending) };
        let _ = done.send(result);
    }).map_err(|_| unavailable())?;
    let opened = tokio::time::timeout(Duration::from_secs(8), result).await
        .ok().and_then(|r| r.ok()).is_some_and(|r| r.is_ok());
    if !opened { cancel.cancel(); close(window, view)?; }
    else {
        tauri::async_runtime::spawn(async move {
            cancel.cancelled().await;
            let _ = close(window, view);
        });
    }
    Ok(opened)
}

pub(super) fn close(window: WebviewWindow, id: Uuid) -> Result<()> {
    window.run_on_main_thread(move || {
        if REQUEST.get() == Some(id) { REQUEST.set(None); }
        VIEW.with(|slot| {
            if slot.borrow().as_ref().is_some_and(|v| v.id == id) { slot.borrow_mut().take(); }
        });
    }).map_err(|_| unavailable())
}

pub(super) fn update(window: WebviewWindow, id: Uuid, bounds: Bounds, snapshot: Value) -> Result<()> {
    let rect = bounds_rect(bounds, window.scale_factor().map_err(|_| unavailable())?)?;
    let data = snapshot.to_string();
    if data.len() > 256 * 1024 { return Err(unavailable()); }
    window.run_on_main_thread(move || VIEW.with(|slot| {
        let slot = slot.borrow();
        if let Some(view) = slot.as_ref().filter(|view| view.id == id && !view.cancel.is_cancelled()) {
            unsafe {
                let _ = view.controller.SetBounds(rect);
                let _ = view.controller.NotifyParentWindowPositionChanged();
                let _ = view.controller.SetIsVisible(rect.right > rect.left && rect.bottom > rect.top);
                let _ = view.core.PostWebMessageAsJson(&HSTRING::from(data));
            }
        }
    })).map_err(|_| unavailable())
}

fn wait_result<T>(rx: std::sync::mpsc::Receiver<T>) -> windows::core::Result<T> {
    rx.try_recv().map_err(|_| windows::core::Error::from(windows::Win32::Foundation::E_ABORT))
}

type Assets = (String, BTreeMap<String, Vec<u8>>);

unsafe fn create(window: &WebviewWindow, parent: HWND, id: Uuid, rect: RECT,
    folder: std::path::PathBuf, assets: Assets, cancel: CancellationToken,
) -> Result<()> {
    let (tx, rx) = std::sync::mpsc::channel();
    let options = CoreWebView2EnvironmentOptions::default();
    options.set_allow_single_sign_on_using_os_primary_account(false);
    options.set_additional_browser_arguments("--disable-background-networking --dns-prefetch-disable +        --proxy-server=http://127.0.0.1:9 --proxy-bypass-list=<-loopback> +        --force-webrtc-ip-handling-policy=disable_non_proxied_udp".into());
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let folder = HSTRING::from(folder.as_os_str());
    CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |callback| CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &folder, &options, &callback).map_err(Into::into)),
        Box::new(move |result, environment| {
            result?;
            let _ = tx.send(environment);
            Ok(())
        }),
    ).map_err(|_| unavailable())?;
    let environment = wait_result(rx).map_err(browser_error)?.ok_or_else(unavailable)?;
    if REQUEST.get() != Some(id) || cancel.is_cancelled() { return Err(cancelled()); }
    let environment10: ICoreWebView2Environment10 = environment.cast().map_err(browser_error)?;
    let options = environment10.CreateCoreWebView2ControllerOptions().map_err(browser_error)?;
    options.SetProfileName(&HSTRING::from("MijiaPluginDetail")).map_err(browser_error)?;
    options.SetIsInPrivateModeEnabled(true).map_err(browser_error)?;
    let (tx, rx) = std::sync::mpsc::channel();
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |callback| environment10.CreateCoreWebView2ControllerWithOptions(parent, &options, &callback).map_err(Into::into)),
        Box::new(move |result, controller| {
            result?;
            let _ = tx.send(controller);
            Ok(())
        }),
    ).map_err(|_| unavailable())?;
    let controller = wait_result(rx).map_err(browser_error)?.ok_or_else(unavailable)?;
    let result: windows::core::Result<_> = (|| {
        controller.SetIsVisible(false)?;
        controller.SetBounds(rect)?;
        let core = controller.CoreWebView2()?;
        configure(window, &controller, &core, environment, id, assets, cancel.clone())?;
        Ok(core)
    })();
    let core = match result {
        Ok(core) if REQUEST.get() == Some(id) && !cancel.is_cancelled() => core,
        _ => { let _ = controller.Close(); return Err(unavailable()); }
    };
    VIEW.with(|slot| *slot.borrow_mut() = Some(Viewer {id, controller, core, cancel}));
    Ok(())
}

unsafe fn configure(window: &WebviewWindow, controller: &ICoreWebView2Controller, core: &ICoreWebView2,
    environment: ICoreWebView2Environment, id: Uuid, assets: Assets, cancel: CancellationToken,
) -> windows::core::Result<()> {
    let (entry, files) = assets;
    let wrapper = format!("{ORIGIN}/host/{id}/");
    let prefix = format!("{ORIGIN}/page/{id}/");
    let entry = format!("{prefix}{entry}");
    let title = "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'>";
    let html = format!("{title}<link rel=stylesheet href=wrapper.css><iframe title='插件详情' sandbox=allow-scripts referrerpolicy=no-referrer data-entry='{entry}'></iframe><script src=wrapper.js></script>");
    let settings = core.Settings()?;
    settings.SetAreHostObjectsAllowed(false)?;
    settings.SetAreDefaultContextMenusEnabled(false)?;
    settings.SetAreDevToolsEnabled(false)?;
    settings.SetAreDefaultScriptDialogsEnabled(false)?;
    settings.SetIsStatusBarEnabled(false)?;
    let _ = controller.cast::<ICoreWebView2Controller2>()?.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {A:0,R:0,G:0,B:0});
    let core22: ICoreWebView2_22 = core.cast()?;
    core22.AddWebResourceRequestedFilterWithRequestSourceKinds(
        &HSTRING::from("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL)?;
    let mut registration = 0;
    let wrapper_request = wrapper.clone();
    let prefix_request = prefix.clone();
    let cancel_request = cancel.clone();
    let in_frame_csp = format!("default-src 'none'; script-src {prefix}; style-src {prefix}; img-src {prefix}; font-src {prefix}; connect-src 'none'; webrtc 'block'; object-src 'none'; frame-src 'none'; worker-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors {ORIGIN}; sandbox allow-scripts");
    let wrapper_csp = format!("default-src 'none'; script-src {wrapper}; style-src {wrapper}; connect-src 'none'; webrtc 'block'; frame-src {prefix}; base-uri 'none'; form-action 'none'; frame-ancestors 'none'");
    core.add_WebResourceRequested(&WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()); };
        let request = args.Request()?;
        let url = read_string(|p| request.Uri(p))?;
        let method = read_string(|p| request.Method(p))?;
        let mut hit = None;
        if !cancel_request.is_cancelled() && method == "GET" {
            if let Some(file) = url.strip_prefix(&wrapper_request) {
                hit = match file {
                    "" => Some((html.as_bytes(), "text/html; charset=utf-8", &wrapper_csp)),
                    "wrapper.js" => Some((WRAPPER_SCRIPT.as_bytes(), "text/javascript; charset=utf-8", &wrapper_csp)),
                    "wrapper.css" => Some((b"html,body,iframe{width:100%;height:100%;margin:0;border:0;display:block;overflow:hidden}" as &[u8], "text/css", &wrapper_csp)),
                    _ => None,
                };
            } else if let Some(file) = url.strip_prefix(&prefix_request) {
                if let Some(bytes) = files.get(file) {
                    hit = detail::content_type(file).map(|mime| (bytes.as_slice(), mime, &in_frame_csp));
                }
            }
        }
        let (bytes, mime, csp, status, reason) = match hit {
            Some((bytes, mime, csp)) => (bytes, mime, csp.as_str(), 200, "OK"),
            None => (&[] as &[u8], "text/plain", "default-src 'none'", 403, "Forbidden"),
        };
        let headers = HSTRING::from(format!("Content-Type: {mime}\r\nContent-Security-Policy: {csp}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nX-DNS-Prefetch-Control: off\r\nAccess-Control-Allow-Origin: null\r\n"));
        let stream = SHCreateMemStream(Some(bytes)).ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_OUTOFMEMORY))?;
        let response = environment.CreateWebResourceResponse(&stream, status, &HSTRING::from(reason), &headers)?;
        args.SetResponse(&response)
    })), &mut registration)?;
    let expected = wrapper.clone();
    core.add_NavigationStarting(&NavigationStartingEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args { args.SetCancel(read_string(|p| args.Uri(p))? != expected)?; }
        Ok(())
    })), &mut registration)?;
    let initial = Cell::new(false);
    core.add_FrameNavigationStarting(&NavigationStartingEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args {
            let valid = read_string(|p| args.Uri(p))? == entry && !initial.replace(true);
            args.SetCancel(!valid)?;
        }
        Ok(())
    })), &mut registration)?;
    core.add_NewWindowRequested(&NewWindowRequestedEventHandler::create(Box::new(|_, args| {
        if let Some(args) = args { args.SetHandled(true)?; }
        Ok(())
    })), &mut registration)?;
    core.cast::<ICoreWebView2_18>()?.add_LaunchingExternalUriScheme(&LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| {
        if let Some(args) = args { args.SetCancel(true)?; }
        Ok(())
    })), &mut registration)?;
    core.add_PermissionRequested(&PermissionRequestedEventHandler::create(Box::new(|_, args| {
        if let Some(args) = args { args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?; }
        Ok(())
    })), &mut registration)?;
    core.cast::<ICoreWebView2_4>()?.add_DownloadStarting(&DownloadStartingEventHandler::create(Box::new(|_, args| {
        if let Some(args) = args { args.SetCancel(true)?; }
        Ok(())
    })), &mut registration)?;
    let sink = window.clone();
    let wrapper_message = wrapper.clone();
    let rate = Cell::new((Instant::now(), 0u32));
    core.add_WebMessageReceived(&WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()); };
        if cancel.is_cancelled() || REQUEST.get() != Some(id)
            || read_string(|p| args.Source(p))? != wrapper_message { return Ok(()); }
        let (since, count) = rate.get();
        let (since, count) = if since.elapsed() >= Duration::from_secs(1) { (Instant::now(), 0) } else { (since, count) };
        if count >= 24 { return Ok(()); }
        rate.set((since, count + 1));
        let message = read_string(|p| args.WebMessageAsJson(p))?;
        if message.len() <= MAX_MESSAGE {
            if let Ok(message) = serde_json::from_str::<Value>(&message) {
                let _ = sink.emit("plugin-detail-message", json!({"view":id,"message":message}));
            }
        }
        Ok(())
    })), &mut registration)?;
    let core_for_script = core.clone();
    AddScriptToExecuteOnDocumentCreatedCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| core_for_script.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(RESTRICT_GUEST), &handler).map_err(Into::into)),
        Box::new(|result, _| result),
    ).map_err(|_| windows::core::Error::from(windows::Win32::Foundation::E_ABORT))?;
    core.Navigate(&HSTRING::from(wrapper))
}

fn read_string(get: impl FnOnce(*mut windows::core::PWSTR) -> windows::core::Result<()>) -> windows::core::Result<String> {
    let mut string = windows::core::PWSTR::null();
    get(&mut string)?;
    Ok(webview2_com::CoTaskMemPWSTR::from(string).to_string())
}
