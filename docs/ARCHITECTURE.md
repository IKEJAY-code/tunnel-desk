# Tunnel Desk 架构设计

## 目标与边界

Tunnel Desk 是完全本地运行的 Windows SSH Remote Forward 管理器。前端不接触
私钥、密码或进程句柄；Rust 核心负责配置解析、参数校验、进程生命周期、日志、
端口测试和持久化。应用不修改 SSH config、不降低主机密钥校验，也不修改系统
防火墙或 sshd。

## 组件

```mermaid
flowchart TD
    UI["React / Zustand / i18next"] -->|Tauri commands| Core["Rust command layer"]
    Core --> Config["SSH config evaluator"]
    Core --> Manager["Tunnel manager"]
    Core --> Store["Versioned JSON store"]
    Manager --> Process["One ssh.exe child per tunnel"]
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

```text
idle -> validating -> connecting -> connected
                             |          |
                             v          v
                           failed -> reconnecting
any running state -> stopping -> stopped
```

手动停止通过独立的 watch channel 传给该隧道的 supervisor，永远不会广播杀死
其他 SSH 进程。自动重连采用 `2, 5, 10, 20, 30` 秒退避，成功连接后重置。

连接成功由进程存活、OpenSSH verbose 输出中的 remote forward success，以及
`ExitOnForwardFailure=yes` 共同确认。常见 stderr 模式会映射为稳定的错误码，
由前端国际化成人类可读消息。

## Windows 进程安全

命令使用 `std::process::Command` 参数数组，不经过 shell。Windows 构建设置
`CREATE_NO_WINDOW`，stdin 置空并捕获 stdout/stderr。每个子进程加入带
`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` 的 Job Object：正常退出、强制退出或
应用崩溃时只会清理本应用创建并持有的进程。

## 数据与日志

`%APPDATA%\Tunnel Desk\config.json` 使用带 `schema_version` 的 JSON。
运行时 PID 不持久化。每条隧道使用独立 JSONL 日志，写入前统一脱敏。日志不
记录私钥内容、口令或完整命令行。

## 前后端契约

Tauri command 用于请求/响应；`tunnel://state`、`tunnel://log` 和
`ssh-config://changed` 用于低频增量事件。所有输入在 Rust 边界再次验证，
前端校验只负责即时反馈。

