import type {Glyph} from './site-icon';
import type {SiteLocale} from './site-header';

type Copy = [title: string, description: string];
type Section = [zh: Copy, en: Copy];
type Topic = {icon: Glyph; heading: Section; sections: Section[]};

const topics = {
  guide: {
    icon: 'home',
    heading: [
      ['米家桌面版使用指南', '从安装到扫码登录，找到家庭和房间里的设备，再把常用操作放到手边。'],
      ['Getting started with Mijia Desktop', 'Choose a build, sign in with Xiaomi Home and find your devices by home and room.'],
    ],
    sections: [
      [['选择安装包', '先确认电脑的操作系统和处理器架构。Windows x64 可选择安装版或便携版。使用便携版时请将整个 ZIP 解压到同一目录，双击 mijia-desktop.exe。'],
       ['Choose your build', 'Check your operating system and processor first. On Windows x64, run the installer or extract the entire portable ZIP to one folder and open mijia-desktop.exe.']],
      [['用手机扫码', '在电脑上将「服务器地区」设为手机米家 App 使用的地区，再点击「获取登录二维码」。打开手机米家 App，使用扫码功能扫描二维码，在手机上确认登录。二维码过期时，重新获取后再扫一次。'],
       ['Sign in by QR code', 'Set 服务器地区 (Server region) to match your mobile app, then select 获取登录二维码 (Get QR code). Scan it with the Xiaomi Home mobile app and approve the sign-in on your phone. Request a fresh code if it expires.']],
      [['找到家庭和房间', '点击左上角的家庭名称切换家庭。在「全屋」查找设备，也可以按房间浏览。找不到设备时，先核对手机端的账号、家庭和共享权限。'],
       ['Find your home and room', 'Select the home name at the top left to switch homes. Browse 全屋 (All Home) or choose a room. If a device is missing, check the account, home and sharing permissions on your phone.']],
      [['整理设备卡片', '点击设备名称区域打开详情，右上角的快捷按钮可直接操作。右键或长按卡片可选择尺寸。支持大卡片的设备可直接调节亮度、温度或窗帘位置。'],
       ['Arrange your cards', 'Select the name on a card to see details. The corner shortcut controls the device directly. Right-click or long-press to change size. Supported large cards offer brightness, temperature or curtain controls.']],
      [['Windows 安装版与便携版', 'Windows 10 和 11 x64 可运行安装程序，或完整解压便携 ZIP。需要 Microsoft Edge WebView2。Windows 11 ARM64 为实验版，需要 ARM64 WebView2，不含 x64 遥测服务和 PawnIO。更新时请保持架构一致。'],
       ['Windows installer and portable ZIP', 'On Windows 10 or 11 x64, run the installer or extract the complete ZIP. Both need WebView2. The experimental Windows 11 ARM64 build needs ARM64 WebView2 and excludes the x64 telemetry service and PawnIO. Keep the same architecture when updating.']],
      [['macOS 12 及以上', '在「关于本机」确认 Apple 芯片或 Intel 处理器。实验版提供 DMG 与应用归档，采用临时签名，尚未公证。核对来源与校验值后，若首次启动被拦截，可在「系统设置 → 隐私与安全性」中选择「仍要打开」。'],
       ['macOS 12 and later', 'Check About This Mac for Apple silicon or Intel. Experimental DMG and app archives are ad-hoc signed and unnotarized. After verifying the source and checksum, if the first launch is blocked, go to System Settings → Privacy & Security → Open Anyway.']],
      [['Linux 与跨平台限制', 'Linux 实验版需要 WebKitGTK 4.1 和 Secret Service，按发行版选择 DEB 或 RPM。Linux 官方 DEB/RPM 与 macOS 应用包支持应用内签名更新（Linux 需管理员授权，macOS 因采用临时签名，更新后可能需要再次授权钥匙串或重新登录），并提供实验性的桌面卡片、运行期系统设备通知、全屏监控防息屏与内置 FFmpeg 兼容软解；Windows 硬件代理和退出后后台通知服务仍仅限 Windows，GNOME Wayland 下桌面卡片底层定位受限。'],
       ['Linux and platform limits', 'Linux needs WebKitGTK 4.1 and Secret Service. Choose DEB or RPM for your distribution. Official Linux DEB/RPM packages and macOS app builds support signed in-app updates (Linux asks for administrator authorization, and ad-hoc signed macOS updates may re-prompt for Keychain access or sign-in), and include experimental desktop widgets, in-app system notifications, fullscreen keep-awake and the bundled FFmpeg fallback. The Windows hardware broker and post-exit background notification daemon remain Windows-only, and GNOME Wayland restricts desktop widget positioning.']],
    ],
  },
  download: {
    icon: 'download',
    heading: [
      ['米家电脑版下载', '按操作系统和处理器选择米家桌面版。安装前可以在 GitHub 正式版页面下载 SHA256SUMS，核对文件校验值。'],
      ['Download Mijia Desktop', 'Choose a package for your operating system and processor. Compare its checksum with SHA256SUMS on the GitHub release page before installing.'],
    ],
    sections: [],
  },
  camera: {
    icon: 'grid',
    heading: [
      ['在电脑上查看米家摄像头', '设置多路监控、打开独立小窗，了解录像保存位置和不同型号的播放限制。'],
      ['Watch Xiaomi Home cameras on your computer', 'Set up a camera wall, open a floating player and find recordings saved on your computer.'],
    ],
    sections: [
      [['设置多路监控', '进入「设置 → 监控设置」，选择监控范围和摄像机。可以只看当前家庭，也可以组合多个家庭的画面。进入监控后，将鼠标移到画面上可显示该路的工具栏。'],
       ['Build a camera wall', 'Open 设置 → 监控设置 (Settings → Monitoring). Choose cameras from the current home or across homes. Move the pointer over a feed to reveal its toolbar.']],
      [['只看一路画面', '在摄像机卡片右上角选择「小窗模式」，可将画面置顶，最多同时打开四个小窗。单路全屏时，支持手动云台的机型可以用方向键逐步转动。'],
       ['Keep one feed in view', 'Use 小窗模式 (Mini player) on the camera card to pin a feed above other windows. You can open up to four. In single-camera full screen, use the arrow keys to move a supported pan-and-tilt camera one step at a time.']],
      [['保存截图和录像', '在画面工具栏选择截图或录像。文件默认保存在系统的「视频／米家Desktop」目录，也可以在设置中更改位置。连续录像会自动分段，磁盘满时不会覆盖旧文件。'],
       ['Save snapshots and recordings', 'Use the snapshot and recording buttons on the feed toolbar. Files go to Videos/米家Desktop by default. Change the folder in Settings. Continuous recording saves segments and does not overwrite older files when storage fills up.']],
      [['排查播放失败', '确认手机端已授权查看且摄像机没有休眠。部分旧机型的远程中继仍受限，可先在同一路由器下测试。若系统播放不支持当前编码，客户端会自动回退到内置 FFmpeg 兼容解码，也可通过脱敏诊断确认播放与解码阶段。'],
       ['Troubleshoot playback', 'Check viewing permissions and sleep mode on the phone. Remote relay support varies on older models. Try the same router first. When system playback cannot decode a stream, the client falls back to the bundled FFmpeg decoder; check Diagnostics for playback and decode stages.']],
    ],
  },
  widgets: {
    icon: 'sliders',
    heading: [
      ['Windows 米家桌面小组件', '将常用设备卡片固定到 Windows 桌面，为每台显示器分别设置布局和快捷控制。'],
      ['Windows desktop widgets', 'Pin Xiaomi Home device cards to the Windows desktop and choose a separate layout for each display.'],
    ],
    sections: [
      [['开启显示器', '进入「设置 → 桌面卡片」，选中显示器，开启「在此屏幕显示桌面卡片」。新屏幕可能暂时为空，只有你固定过的卡片才会显示。'],
       ['Enable a display', 'In 设置 → 桌面卡片 (Settings → Desktop cards), select a display and enable cards on that screen. A new screen starts empty until you pin a device.']],
      [['固定并调整大小', '回到首页，右键或长按设备卡片，选择「固定到桌面」。在桌面卡片菜单中可以调整尺寸或取消固定。桌面尺寸与首页、房间页分别保存。'],
       ['Pin and resize a card', 'On the home screen, right-click or long-press a device and choose 固定到桌面 (Pin to desktop). Use the desktop card menu to resize or unpin it. Sizes are saved separately for the desktop, home and individual rooms.']],
      [['使用多台显示器', '为每块屏幕分别设置栅格和四边留白。可以在已启用的显示器之间拖动卡片。拔下显示器或关闭显示开关会保留布局，重新连接或开启后恢复。'],
       ['Work with multiple displays', 'Set the grid and edge spacing per display. Drag cards between enabled screens. Disconnecting or disabling a display preserves its layout for when it returns.']],
    ],
  },
  mcp: {
    icon: 'code',
    heading: [
      ['米家 MCP 接入指南', '让支持 Model Context Protocol 的 AI 助手查询米家设备、控制家电和启动场景。'],
      ['Connect an AI assistant with MCP', 'Use Model Context Protocol to query Xiaomi Home sensors, control appliances and run scenes from a compatible AI assistant.'],
    ],
    sections: [
      [['选择家庭', '使用米家 App 扫码登录后，在「设置 → MCP」查看助手连接状态并开启服务。当前和新发现的家庭默认勾选，可取消不需要的家庭。全部取消后，客户端不再提交米家助手操作。开启 MCP 后，已启用插件的设备默认对助手开放，家庭勾选仅适用于米家助手。'],
       ['Select homes', 'After QR sign-in, open 设置 → MCP (Settings → MCP), check the assistant connection and enable the service. Current and newly discovered homes are selected by default. Clear all selections to stop Xiaomi Home assistant submissions. With MCP enabled, devices from enabled plugins are available by default and are independent of these home selections.']],
      [['配置本机连接', '在支持 Streamable HTTP 的助手中添加本机服务地址，将设置中提供的访问密钥作为 Bearer 凭据填写到 Authorization 请求头。请勿将密钥放在提示词、截图或公开配置里。'],
       ['Configure a local connection', 'Add the local server address to a client that supports Streamable HTTP. Set the Authorization header with the Bearer key from Settings. Keep the key out of chat prompts, screenshots and public configuration files.']],
      [['先试一次查询', '可以先问「客厅的温度是多少？」。设备匹配和操作由米家云端处理，目前支持已验证的中国区服务组合。客户端会传递所选家庭，云端是否严格隔离仍取决于服务端。'],
       ['Try a read first', 'Ask “What is the living room temperature?” Xiaomi Home handles matching and execution in the cloud. Support currently covers verified mainland China service combinations. Desktop passes selected homes to the service. Enforcement depends on the cloud.']],
    ],
  },
  faq: {
    icon: 'cloud',
    heading: [
      ['米家桌面版常见问题', '排查扫码登录、家庭设备缺失、摄像头播放和软件更新问题。'],
      ['Frequently asked questions', 'Troubleshoot sign-in, missing devices, camera playback and updates in Mijia Desktop.'],
    ],
    sections: [
      [['扫码后没有进入首页怎么办？', '先查看弹出的错误提示。若登录服务连接失败，可从 Windows 托盘打开「设置 → 网络」，检查系统代理或自定义 HTTP、HTTPS 代理的地址和端口，然后重新获取二维码。'],
       ['Why am I still on the sign-in page?', 'Check the error message. For a connection failure, use the Windows tray to open 设置 → 网络 (Settings → Network). Check the system proxy or custom HTTP or HTTPS address and port, then request a new QR code.']],
      [['手机里有设备，电脑上为什么找不到？', '核对登录账号、当前家庭和共享权限，再查看「全屋」。同一品类的设备可能使用不同协议，具体读数和控制会随型号及固件变化。'],
       ['Why is a device missing?', 'Check the account, active home and sharing permissions, then look in All Home. Models in the same family can use different protocols, so readings and controls may vary by firmware.']],
      [['更新后版本号没有变化怎么办？', '先在「设置 → 关于」确认版本号。退出正在运行的旧客户端，从下载页选择相同架构和安装方式。使用便携版时，请确认快捷方式指向新解压的目录。'],
       ['Why does the old version still open?', 'Check 设置 → 关于 (Settings → About). Quit the old client, then download the matching architecture and package type. For a portable copy, make sure the shortcut points to the new folder.']],
      [['如何反馈设备问题？', '在「设置 → 关于 → 问题反馈」中选择设备，说明发生问题的操作和现象。提交前检查截图，遮挡个人信息。可用反馈编号在官网查询已公开的处理进展。'],
       ['How do I report a problem?', 'Open 设置 → 关于 → 问题反馈 (Settings → About → Feedback), select a device and describe the steps and what happened. Redact personal details in screenshots. Use your report number to look up published updates on the website.']],
    ],
  },
  changelog: {
    icon: 'folder',
    heading: [
      ['米家桌面版更新日志', '查看正式版的新增功能、设备兼容性改进与修复。点击版本号可查看该版发布文件。'],
      ['Mijia Desktop release notes', 'Browse features, compatibility changes and fixes. Select a version number for its release files.'],
    ],
    sections: [],
  },
} satisfies Record<string, Topic>;

export type Slug = keyof typeof topics;
export const slugs = Object.keys(topics) as Slug[];
export function topic(slug: Slug, locale: SiteLocale) {
  const entry: Topic = topics[slug];
  const i = locale === 'en' ? 1 : 0;
  const [title, description] = entry.heading[i];
  return {title, description, icon: entry.icon, sections: entry.sections.map(pair => pair[i])};
}
