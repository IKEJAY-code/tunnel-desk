# 实施计划

1. 建立 Tauri 2、React、TypeScript、Vite、Tailwind 项目和 CI。
2. 先以单元测试定义端口、冲突、SSH 参数、状态机、重连和脱敏契约。
3. 实现 SSH config 的 Include 展开与 Host 求值。
4. 实现版本化配置存储和 per-tunnel 日志。
5. 实现每隧道独立的 SSH supervisor、无窗口启动、事件与停止。
6. 实现本地 TCP 测试和远程 `ss` / `netstat` 只读检测。
7. 实现 React 界面、Zustand 数据流、中英文、主题与风险确认。
8. 实现系统托盘、关闭到托盘、开机启动和自动连接。
9. 运行 TypeScript、Vitest、Cargo fmt/clippy/test 和 Tauri build。
10. 在 Windows CI 生成 NSIS/MSI 安装包。

