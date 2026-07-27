# Tunnel Desk 架构设计

## 目标与边界

Tunnel Desk 是完全本地运行的 Windows SSH Remote Forward 管理器。前端不接触
私钥、持久化凭据或进程句柄；认证答案只在弹窗本地状态中短暂存在。Rust 核心
负责配置解析、参数校验、进程生命周期、交互认证、日志、端口测试和持久化。
应用不修改 SSH config、不降低主机密钥校验，也不修改系统防火墙或 sshd。

## 组件

```mermaid
flowchart TD
    UI["React / Zustand / i18next"] -->|Tauri commands| Core["Rust command layer"]
    Core --> Config["SSH config evaluator"]
    Core --> Manager["Tunnel manager"]
    Core --> Broker["SSH authentication broker"]
    Core --> Store["Versioned JSON store"]
    Manager --> Process["One ssh.exe child per tunnel"]
    Manager --> Broker
    Process --> Helper["Tunnel Desk AskPass helper mode"]
    Helper -->|user-only named pipe| Broker
    Broker -->|display-safe metadata| UI
    UI -->|transient response| Broker
    Manager --> Probe["Local / remote TCP probes"]
    Manager --> Logs["Per-tunnel JSONL logs"]
    Manager -->|typed events| UI
    Process --> Job["Windows Job Object"]
```

## SSH config 求值

解析器先按原位置展开 `Include`，支持相对路径、绝对路径、`~`、`%VAR%`、
`$VAR`、通配路径和 UTF-8 文件。随后收集非通配 Host 别名，并为每个别名单独
遍历配置。Host 模式匹配时使用 OpenSSH 的“首次取得的值生效”语义，因此
`Host *` 可提供默认值，但不会出现在可选服务器列表。重复别名合并为一个最终
Host，同时保留来源文件信息。

## 隧道状态机

状态只有一个枚举值：

```mermaid
stateDiagram-v2
    [*] --> idle
    idle --> validating
    validating --> connecting
    connecting --> awaitingAuthentication
    awaitingAuthentication --> connecting
    connecting --> connected
    connecting --> failed
    awaitingAuthentication --> failed
    connected --> failed
    connected --> reconnecting
    failed --> reconnecting
    reconnecting --> connecting
    validating --> stopping
    connecting --> stopping
    awaitingAuthentication --> stopping
    connected --> stopping
    reconnecting --> stopping
    stopping --> stopped
    stopped --> idle
```

手动停止通过独立的 watch channel 传给该隧道的 supervisor，永远不会广播杀死
其他 SSH 进程。自动重连采用 `2, 5, 10, 20, 30` 秒退避，成功连接后重置。

连接成功由进程存活、OpenSSH verbose 输出中的 remote forward success，以及
`ExitOnForwardFailure=yes` 共同确认。常见 stderr 模式会映射为稳定的错误码，
由前端国际化成人类可读消息。

## 交互式 SSH 认证

每次 SSH 尝试创建独立的认证会话、不可猜测的命名管道和能力令牌。
`SSH_ASKPASS` 指向当前 Tunnel Desk 可执行文件；帮助进程在 Tauri 初始化前进入
短生命周期模式，定位最近的 `ssh.exe` 父进程，并通过长度受限的换行 JSON 协议
将问题送到 broker。命名管道 ACL 只允许当前 Windows 用户与 SYSTEM，并拒绝
远程客户端；ACL 创建失败时认证关闭而不是降级到开放管道。

broker 在验证会话 ID、隧道 ID 和能力令牌后才公开请求。React 只收到请求 ID、
隧道名、问题类型、提示文本和序号。答案作为一次 Tauri 调用的瞬时参数返回，
不会进入 Zustand、事件、日志或进程参数。

密码和密钥口令可由用户选择保存在零化的进程内存容器中。每次尝试按 AskPass
帮助进程最近的 SSH 父进程分配阶段序号，因此 `ProxyJump` 的跳板机和目标机即使
都显示 `Password:`，也能分别重放正确答案。同一阶段立即重复问题表示缓存答案
被拒绝，该条记录会被淘汰。验证码、主机确认和未知问题永不缓存。

等待用户回答时，隧道进入 `awaitingAuthentication`，Remote Forward 的 15 秒
确认预算暂停。取消认证或拒绝主机密钥会停止本次 SSH 且禁止自动重连；普通网络
断线仍使用原有退避策略。

## Windows 进程安全

命令使用 `std::process::Command` 参数数组，不经过 shell。Windows 构建设置
`CREATE_NO_WINDOW`，stdin 置空并捕获 stdout/stderr。交互输入由 AskPass
命名管道提供，不依赖终端。每个子进程加入带
`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` 的 Job Object：正常退出、强制退出或
应用崩溃时只会清理本应用创建并持有的进程。

## 数据与日志

`%APPDATA%\Tunnel Desk\config.json` 使用带 `schema_version` 的 JSON。
运行时 PID 不持久化。每条隧道使用独立 JSONL 日志，写入前统一脱敏。日志不
记录私钥内容、口令、认证令牌、管道名或完整命令行。选择“本次运行记住”的
凭据仅在内存中存在，应用退出时随零化容器清除。

## 前后端契约

Tauri command 用于请求/响应；`tunnel://state`、`tunnel://log`、
`ssh-config://changed`、`ssh-auth://requested` 和 `ssh-auth://resolved`
用于低频增量事件。认证事件只有公开元数据；启动时前端还会查询 broker 的待处理
队列，以覆盖自动连接早于事件监听器的情况。所有输入在 Rust 边界再次验证，
前端校验只负责即时反馈。

