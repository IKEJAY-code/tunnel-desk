# Tunnel Desk · 隧道管家

Tunnel Desk 是一款面向 Windows 的 SSH Remote Forward 桌面管理器。它实时读取
`%USERPROFILE%\.ssh\config`，用独立、无终端窗口的 `ssh.exe` 子进程维护多条
远程端口转发，并提供交互式 SSH 认证、状态检测、自动重连、端口测试、日志、
托盘和中英文界面。

> 当前版本：[v0.2.0](https://github.com/IKEJAY-code/tunnel-desk/releases/tag/v0.2.0)

## 下载安装

- [下载 v0.2.0 Windows 安装包（EXE / MSI）](https://github.com/IKEJAY-code/tunnel-desk/releases/tag/v0.2.0)
- [下载最新版本](https://github.com/IKEJAY-code/tunnel-desk/releases/latest)
- [查看全部版本](https://github.com/IKEJAY-code/tunnel-desk/releases)

## 功能

- 解析 `Host`、`HostName`、`User`、`Port`、`IdentityFile`、`ProxyJump`、
  `ProxyCommand`、`ServerAliveInterval`、`ServerAliveCountMax` 和 `Include`
- 支持多别名、通配 Host、首值继承、重复 Host、相对/绝对 Include、`~`、
  Windows 环境变量、通配文件、中文路径和 UTF-8
- 文件变化后约 2 秒内自动刷新，也可手动刷新
- 每条隧道独立 PID、标准流、状态机、日志、停止信号和重连计时
- Windows `CREATE_NO_WINDOW` 静默启动；参数以数组传入，不经过 shell
- 未配置密钥时可在应用内输入 SSH 密码；加密私钥可输入密钥口令
- 支持 `ProxyJump` 多阶段认证，跳板机和目标机可依次输入不同密码
- 支持验证码、自定义键盘交互问题和新主机密钥接受/拒绝
- 密码与密钥口令可选择仅在本次运行期间记忆，退出后清除且不写入磁盘
- Windows Job Object 在应用退出或异常终止后清理本应用创建的 SSH 子进程
- 单实例保护：重复启动只会唤醒已有窗口，不会创建第二套隧道进程
- 可验证的进程租约：异常退出后仅回收 PID、创建时间和程序路径均匹配的 SSH
- 使用 OpenSSH verbose 成功消息和 `ExitOnForwardFailure=yes` 确认转发生效
- 自动识别认证失败、主机密钥失败、端口占用、转发被禁、超时、DNS 与网络错误
- 本地 TCP 测试，以及通过 SSH 自动执行 `ss -lnt` / `netstat -lnt` 的远程测试
- 每隧道 JSONL 日志、搜索、清空、复制与导出；写入前统一脱敏
- 关闭到托盘、全部连接/断开、异常计数、开机启动和启动时自动连接
- 简体中文 / English 即时切换，浅色 / 深色 / 跟随系统
- 带版本号的 JSON 配置和窗口状态持久化

## 安全模型

Tunnel Desk 不把 SSH 密码或密钥口令写入磁盘、日志、配置、事件或命令行。
勾选“在本次运行期间记住”时，只会将可复用的密码或密钥口令保存在进程内存中，
退出应用后立即清除；验证码、主机确认和未知问题不会记忆。应用不读取私钥文件
内容，不修改 SSH config、系统防火墙或 sshd。

认证仍由 Windows OpenSSH 执行。应用通过当前用户专属的 Windows 命名管道转发
AskPass 问题，并为每次 SSH 尝试使用随机管道名和能力令牌。应用不会添加
`StrictHostKeyChecking=no`；新主机必须由用户明确接受，主机密钥发生变化时
不会自动放行。远程监听默认是 `127.0.0.1`；选择 `0.0.0.0`、`::`、`[::]`
或 `*` 时必须确认风险。

## SSH 认证流程

```mermaid
flowchart TD
    Start["连接隧道"] --> SSH["Windows OpenSSH 启动"]
    SSH --> Existing{"密钥 / ssh-agent<br/>可以直接认证？"}
    Existing -->|是| Forward["确认 Remote Forward"]
    Existing -->|否| AskPass["AskPass 帮助进程收到认证问题"]
    AskPass --> Pipe["当前用户专属命名管道<br/>校验会话 ID 与随机能力令牌"]
    Pipe --> Stage["按 SSH 父进程识别阶段<br/>跳板机 / 目标机"]
    Stage --> Cached{"本次运行内存中<br/>有匹配答案？"}
    Cached -->|是| SSH
    Cached -->|否| Waiting["隧道状态：等待认证"]
    Waiting --> UI{"应用内认证弹窗"}
    UI -->|密码 / 密钥口令| Remember{"是否仅本次运行记住？"}
    Remember -->|是| Memory["零化内存容器"]
    Remember -->|否| Reply["一次性回答"]
    Memory --> Reply
    UI -->|验证码 / 自定义问题| Reply
    UI -->|接受新主机密钥| Reply
    UI -->|拒绝或取消| Stop["停止本次连接，不自动重试"]
    Reply --> SSH
    SSH --> More{"ProxyJump 还有下一阶段？"}
    More -->|是| AskPass
    More -->|否| Forward
    Forward --> Connected["隧道已连接"]
```

自动连接或静默启动遇到认证问题时，隧道会保持“等待认证”，确认超时暂停计算。
打开主窗口后即可继续输入；停止隧道会同时取消所有等待中的认证帮助进程。

## 技术栈

- Tauri 2 / Rust / Tokio
- React 19 / TypeScript strict / Vite
- Tailwind CSS 4 + 定制桌面组件
- Zustand / i18next / Lucide
- Tauri autostart、single-instance 与 window-state 插件

架构细节见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)。

## Windows 开发环境

1. 安装 Node.js 22 LTS。
2. 安装 Rust stable（建议通过 `rustup`），并加入 `rustfmt`、`clippy`。
3. 安装 Visual Studio 2022 Build Tools，选择“使用 C++ 的桌面开发”。
4. 安装 Microsoft Edge WebView2 Runtime。Windows 10/11 通常已经包含。
5. 确保 `ssh.exe` 可用。Windows 可选功能中的 OpenSSH Client 即可。

Tauri 的 Windows 前置依赖以
[官方文档](https://v2.tauri.app/start/prerequisites/)为准。

## 运行

```powershell
npm install
npm run tauri dev
```

仅验证前端：

```powershell
npm run dev
npm run build
npm run test
```

## 测试与质量检查

```powershell
npm run test
npm run build
cargo fmt --manifest-path src-tauri/Cargo.toml --all --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
```

测试覆盖：

- SSH config 基础、多 Host、`Host *`、首次值生效、Include、重复别名
- Windows 环境变量与绝对路径识别、中文 Include 路径
- 端口范围与远程端点冲突
- SSH 参数数组与用户 ServerAlive 配置尊重
- 九状态状态机、等待认证暂停超时与进程退出后的状态决策
- 密码、密钥口令、验证码、主机确认和多阶段凭据重放
- 当前用户专属命名管道、能力令牌、消息长度限制和取消隔离
- `2, 5, 10, 20, 30` 秒自动重连退避
- 配置 JSON 序列化、反序列化与未来版本拒绝
- 日志脱敏和 SSH stderr 错误分类
- 进程租约序列化、PID 复用防护与异常启动恢复决策
- 中文非空日志渲染、日志返回导航和页面错误隔离
- 从 Include 解析到校验、参数生成的集成流水线

## 构建 Windows 安装包

在 Windows 开发环境中执行：

```powershell
npm run tauri build
```

项目配置同时生成：

- `src-tauri\target\release\bundle\nsis\*.exe`
- `src-tauri\target\release\bundle\msi\*.msi`

NSIS 使用当前用户安装模式，不需要管理员权限。`.github/workflows/windows.yml`
也会在 `windows-latest` 上执行前端测试、Rust 测试、Clippy 和完整打包，并上传
安装包 artifact。

## 首次使用

1. 在 `%USERPROFILE%\.ssh\config` 中准备至少一个非通配 `Host`。
2. 启动 Tunnel Desk，在“SSH Hosts”页确认目标已解析。
3. 新建隧道，选择 Host，填写本地服务端口与远程监听端口。
4. 先测试本地端口。即使当前没有服务监听，也可明确确认后保存。
5. 点击“连接”。如果密钥或 ssh-agent 无法直接认证，按弹窗输入密码、密钥
   口令或验证码；使用跳板机时可能会依次出现多个认证请求。
6. 状态只有在 OpenSSH 确认 remote forward 成功后才会变绿。
7. 在更多菜单中测试远程监听端口或查看该隧道的实时日志。
8. 关闭主窗口后应用默认驻留托盘；从托盘选择“退出软件”才会停止全部隧道。

## 手动验收流程

准备一台允许 `AllowTcpForwarding` 的 Linux SSH 服务器，以及 Windows 本地端口
`127.0.0.1:7897` 上的测试服务。

```powershell
python -m http.server 7897 --bind 127.0.0.1
```

在应用创建规则：

```text
本机 127.0.0.1:7897
服务器 <Host> · 127.0.0.1:7922
```

验收：

1. 连接后状态为绿色“已连接”，PID 非空，日志出现
   `remote_forward_confirmed`。
2. 应用的“测试远程端口”显示 `7922` 正在监听。
3. 在服务器执行 `curl http://127.0.0.1:7922`，应访问到 Windows 本地服务。
4. 停止本地服务，应用的本地测试应给出警告，但 SSH 隧道仍保持。
5. 断开服务器网络，状态应立即失败并按 2/5/10/20/30 秒重连。
6. 点击手动停止后，等待超过 30 秒，确认没有再启动。
7. 创建相同 Host、相同远程地址和端口的第二条配置，应被拒绝。
8. 设置远程地址为 `0.0.0.0`，必须出现公网暴露风险确认。
9. 关闭窗口，确认托盘仍在且隧道继续；从托盘退出，确认对应 PID 已结束。
10. 使用未配置密钥的 Host，确认应用内可输入密码并成功连接。
11. 使用带口令的私钥，确认弹窗显示密钥口令类型且输入被遮罩。
12. 使用 `ProxyJump`，确认跳板机与目标机的密码请求按顺序出现且可分别回答。
13. 勾选本次运行记忆后重连，确认可自动重放；退出并重启应用后必须再次输入。

更完整的异常退出验收步骤见
[docs/windows-crash-recovery-test.md](docs/windows-crash-recovery-test.md)。

## 异常退出与远程端口释放

Tunnel Desk 为每个由本软件启动的 SSH 进程保存一份最小化运行时租约。下次启动
时，只有 PID、Windows 进程创建时间和 `ssh.exe` 完整路径全部一致，软件才会
终止该遗留进程。PID 被系统复用、进程路径不同或身份无法验证时，软件不会执行
清理，也不会按进程名批量结束 SSH。

如果 Windows 被直接断电，本地 SSH 进程已经消失，但远程服务器可能暂时还没有
发现 TCP 会话断开。这时远程端口会短暂显示“已被占用”。Tunnel Desk 不会在
服务器上执行 `kill`、`pkill`、`fuser` 等无法可靠确认归属的命令，而是按
2、5、10、20、30 秒自动重试，并在卡片上显示下一次重试时间。

由你管理的 SSH 服务器可以通过合理配置 `ClientAliveInterval` 和
`ClientAliveCountMax` 缩短失联会话的清理时间。修改服务端 `sshd_config`
属于服务器管理操作，Tunnel Desk 不会自动更改。

## 数据位置

默认配置位于 `%APPDATA%\Tunnel Desk\config.json`，日志位于同目录的 `logs`。
活动 SSH 的最小化租约位于 `runtime\leases`；其中只包含隧道 ID、PID、进程
创建时间、程序路径、参数哈希和脱敏后的转发端点，不包含密码、私钥内容或完整
SSH 命令。选择本次运行记忆的凭据只存在于进程内存，不进入该目录。日志导出
默认写入当前用户的“下载”目录。

## 项目结构

```text
src/                      React UI、状态、国际化和前端测试
src-tauri/src/            Rust 命令、解析器、进程、托盘、日志与存储
src-tauri/tests/          Rust 集成测试
src-tauri/capabilities/   Tauri 2 权限
docs/                     架构与实施设计
.github/workflows/        Windows 全量构建与打包
```

## License

MIT
