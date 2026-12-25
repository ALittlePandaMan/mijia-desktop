use super::*;
use crate::cloud_assistant::{self as assistant, protocol, transport::{Wire, Endpoint, Emit, Io}};
use crate::auth::Credentials;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use super::super::{assistant_result::tests::queued_record, journal::Record};

fn store(root: &tempfile::TempDir, route: &str) -> (Arc<Journal>, Record) {
    let journal = Arc::new(Journal::open(root.path().join("requests.jsonl")).unwrap());
    let record = queued_record(route);
    journal.admit(record.clone()).unwrap();
    (journal, record)
}

#[test]
fn assistant_journal_is_idempotent_conflict_checked_and_never_resumes_on_restart() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("requests.jsonl");
    let journal = Journal::open(path.clone()).unwrap();
    let mut r = queued_record("simple");
    let task = r.assistant.as_mut().unwrap();
    task.request_attempted = true;
    task.request_submitted = None;
    task.phase = "submitting".into();
    assert!(journal.admit(r.clone()).unwrap());
    assert!(!journal.admit(r.clone()).unwrap());
    let mut changed = r.clone();
    changed.fingerprint = "different".into();
    assert_eq!(journal.admit(changed).unwrap_err().kind, "requestConflict");
    drop(journal);
    let journal = Journal::open(path).unwrap();
    let restored = journal.lookup(&r.scope, &r.request_id).unwrap().unwrap();
    assert_eq!(restored.task_status, "interrupted");
    assert_eq!(restored.assistant.as_ref().unwrap().phase, "interrupted");
    assert_eq!(restored.summary()["outcome"], "unknown");
    assert_eq!(restored.summary()["retryWrite"], false);
    assert!(!journal.admit(restored).unwrap());
}

fn answer() -> protocol::Event { protocol::event("ANSWER", json!({"delta":"synthetic progress"})).unwrap() }

#[tokio::test]
async fn bare_task_lookup_waits_through_progress_and_returns_on_completion() {
    use crate::mcp_core::executor::{lookup_wait_ms, Executor, MAX_WAIT_MS};
    let root = tempfile::tempdir().unwrap();
    let (journal, record) = store(&root, "simple");
    let executor = Executor::new(journal.clone());
    let (scope, id) = (&record.scope, &record.request_id);
    let default_wait = lookup_wait_ms(&json!({"requestId":id}));
    assert_eq!(default_wait, MAX_WAIT_MS);
    assert_eq!(lookup_wait_ms(&json!({"waitMs":0})), 0);
    assert_eq!(lookup_wait_ms(&json!({"details":true})), 0);
    assert_eq!(lookup_wait_ms(&json!({"cursor":"mock"})), 0);
    assert_eq!(lookup_wait_ms(&json!({"waitMs":130})), 130);
    assert_eq!(lookup_wait_ms(&json!({"waitMs":9000})), MAX_WAIT_MS);
    {
        let wait = executor.wait(scope, id, None, default_wait);
        tokio::pin!(wait);
        let short = std::time::Duration::from_millis(15);
        assert!(tokio::time::timeout(short, &mut wait).await.is_err());
        journal.assistant(scope, id, record.assistant.clone().unwrap()).unwrap();
        executor.changed.notify_waiters();
        assert!(tokio::time::timeout(short, &mut wait).await.is_err());
        let progress = executor.wait(scope, id, Some(record.revision), default_wait).await.unwrap();
        assert!(progress.revision > record.revision);
        journal.end(scope, id, "completed", None).unwrap();
        executor.changed.notify_waiters();
        let done = tokio::time::timeout(std::time::Duration::from_secs(1), wait)
            .await.unwrap().unwrap();
        assert_eq!(done.task_status, "completed");
    }
    assert!(journal.assistant(scope, id, record.assistant.clone().unwrap()).is_err());
}

#[test]
fn duplicate_bounded_progress_does_not_write_but_phase_and_submit_boundaries_do() {
    let root = tempfile::tempdir().unwrap();
    let journal = Arc::new(Journal::open(root.path().join("requests.jsonl")).unwrap());
    let mut record = queued_record("simple");
    // Fill the first 99 slots in memory. Exercise the real journal across the boundary.
    let task = record.assistant.as_mut().unwrap();
    for ms in 0..99 { assert!(task.record_progress(answer(), ms)); }
    journal.admit(record.clone()).unwrap();
    let recorder = Recorder::new(journal.clone(), record.scope.clone(), record.request_id.clone(), Instant::now(), CancellationToken::new());
    assert!(recorder.record(answer()));
    let before = std::fs::metadata(journal.path()).unwrap().len();
    for _ in 100..1000 { assert!(!recorder.record(answer())); }
    assert_eq!(std::fs::metadata(journal.path()).unwrap().len(), before);
    let mut event = answer(); event.status = "tool".into(); assert!(recorder.record(event));
    let submit = || protocol::Event { kind:"SUBMIT".into(),status:"submitting".into(),content:String::new(),session_id:String::new(),turn_id:String::new(),code:None,recoverable:false,answer_snapshot:false,metadata:vec![] };
    assert!(recorder.record(submit())); assert!(recorder.record(submit()));
    let current = journal.lookup(&record.scope, &record.request_id).unwrap().unwrap();
    let task = current.assistant.unwrap(); assert!(task.request_attempted); assert!(task.request_submitted.is_none());
    assert_eq!(task.events.len(), 100); assert_eq!(task.trace.len(), 100);
    assert!(std::fs::metadata(journal.path()).unwrap().len() > before);
    journal.end(&record.scope, &record.request_id, "completed", None).unwrap();
    let revision = journal.lookup(&record.scope, &record.request_id).unwrap().unwrap().revision;
    assert!(!recorder.record(answer()));
    assert_eq!(journal.lookup(&record.scope, &record.request_id).unwrap().unwrap().revision, revision);
}

#[derive(Default)]
struct NoSubmission(AtomicUsize);
impl Wire for NoSubmission {
    fn scope<'a>(&'a self, _: &'a str, _: CancellationToken) -> Io<'a, String> { Box::pin(async { panic!("unexpected authorization") }) }
    fn post<'a>(&'a self, _: &'a Credentials, _: &'a str, _: Endpoint, _: Value, _: &'a str, _: CancellationToken) -> Io<'a, Value> {
        Box::pin(async move { self.0.fetch_add(1, Ordering::SeqCst); Ok(json!({})) })
    }
    fn stream<'a>(&'a self, _: &'a Credentials, _: &'a str, _: &'a str, _: &'a str, _: CancellationToken, _: Emit) -> Io<'a, ()> {
        Box::pin(async move { self.0.fetch_add(1, Ordering::SeqCst); Ok(()) })
    }
}
#[tokio::test]
async fn production_recorder_disk_failure_cancels_before_simple_or_complex_submission() {
    for route in ["simple", "complex"] {
        let root = tempfile::tempdir().unwrap();
        let (journal, record) = store(&root, route);
        let proof = assistant::scope::delegate(record.assistant.as_ref().unwrap().scope.clone(), &["1".into()]).unwrap();
        let queued = queued_record(route);
        journal.admit(queued.clone()).unwrap();
        journal.fail_storage();
        let credentials = Credentials { user_id:"1".into(),security:"AAECAwQFBgcICQoLDA0ODw==".into(),service_token:"synthetic".into(),region:"cn".into(),device_id:"mock".into(),service_id:"mijia".into(),c_user_id:"mock".into() };
        let wire = Arc::new(NoSubmission::default());
        let dispatcher = assistant::dispatch::Dispatcher::default();
        for pending in [&record, &queued] {
            let cancel = CancellationToken::new();
            let recorder = Arc::new(Recorder::new(journal.clone(), pending.scope.clone(), pending.request_id.clone(), Instant::now(), cancel.clone()));
            let request = protocol::Request {query:"模拟请求".into(),complexity:route.into(),request_id:pending.request_id.clone(),home_id:Some("1".into())};
            let progress = recorder.clone();
            let result = dispatcher.run(&cancel, assistant::execution::run(wire.clone(), &credentials, "synthetic", &request, &proof, cancel.clone(), Arc::new(move |event| { progress.record(event); }))).await;
            assert_eq!(result.unwrap_err().kind, "assistantCancelled");
            if pending.request_id == record.request_id {
                assert_eq!(recorder.error().unwrap().kind, "journalUnavailable");
            }
            assert!(cancel.is_cancelled());
            assert_eq!(wire.0.load(Ordering::SeqCst), 0);
        }
    }
}
