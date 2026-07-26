# Windows 异常恢复与活动日志验收

本文用于在 Windows 10/11 上验证 Tunnel Desk 0.1.1 的单实例、进程租约、
远程端口恢复和活动日志修复。

## 准备

在项目目录打开 PowerShell：

```powershell
npm install
cargo fmt --manifest-path src-tauri\Cargo.toml
cargo test --manifest-path src-tauri\Cargo.toml
npm run tauri dev
```

准备一条可连接的 SSH Remote Forward 配置，并确保本地测试端口有服务监听。
记录隧道卡片显示的 PID。

## 1. 中文活动日志

1. 将界面语言切换为“简体中文”。
2. 成功连接一次，确保该隧道已有日志。
3. 从左侧“活动日志”进入，再从隧道卡片“查看日志”进入。
4. 确认日志时间、级别、隧道名称和消息均正常显示，窗口不会变白。
5. 点击标题左侧返回按钮，确认回到隧道列表。

预期：两种入口都正常；不需要重启应用。

## 2. 单实例

1. 保持 Tunnel Desk 和至少一条隧道运行。
2. 再次启动同一个 `tunnel-desk.exe`。

预期：

- 已有主窗口被显示并获得焦点；
- 系统托盘中仍只有一个 Tunnel Desk 图标；
- 不会创建第二条相同 SSH 子进程。

## 3. 正常异常退出恢复

1. 启动隧道并记录 PID。
2. 使用任务管理器结束 `tunnel-desk.exe`，不要手工结束 `ssh.exe`。
3. 重新启动 Tunnel Desk。
4. 查看该隧道的生命周期日志和系统进程。

预期：

- Job Object 正常工作时，旧 SSH 已随应用退出，启动日志记录
  `orphan_process_missing` 并删除旧租约；
- 如果旧 SSH 确实仍存在，只有租约身份完全匹配时才会被回收，日志记录
  `orphan_recovered`；
- 应用随后可以建立新隧道。

## 4. PID 复用防护

此项建议仅在测试副本中执行。

1. 在 `%APPDATA%\Tunnel Desk\runtime\leases` 找到测试隧道的 JSON 租约。
2. 保留 PID，但将 `creationTime100ns` 修改为其他数值。
3. 保持该 PID 对应进程运行并重新启动应用。

预期：

- 进程不会被终止；
- 日志记录 `orphan_identity_mismatch`；
- 不会执行按名称批量结束 `ssh.exe` 的操作。

## 5. 身份无法验证

让测试租约指向当前用户无权查询的进程，或使用测试替身令查询返回
Access Denied。

预期：

- 目标进程不会被终止；
- 租约保留，日志记录 `orphan_identity_unverified`；
- 该隧道的启动被阻止并显示安全清理失败，其他隧道不受影响。

## 6. 断电后的远程端口占用

1. 建立隧道后直接关闭或断开 Windows 客户端电源。
2. 在远程服务器尚未释放旧 SSH 会话时重新启动 Windows 和 Tunnel Desk。
3. 再次连接同一隧道。

预期：

- 卡片显示“正在重连”和远程端口释放说明；
- 显示距下一次重试的时间；
- 重试间隔为 2、5、10、20、30 秒，之后保持 30 秒；
- 服务器释放旧会话后自动恢复连接；
- 软件不会在服务器执行通用进程终止命令。

## 7. 手动停止优先

在远程端口释放重试期间点击“断开”，等待至少 35 秒。

预期：状态变为“已停止”，不会再次启动 SSH。

## 8. 页面错误隔离

运行前端测试：

```powershell
npm test -- --run src/components/PageErrorBoundary.test.tsx
```

预期：抛出渲染异常的页面只替换活动内容区域；返回和重试操作均通过测试，
应用侧栏与顶部结构不受影响。
