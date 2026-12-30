# 切面与分层日志规范

先回答两个问题。**发生了什么业务变化？这次操作为什么慢或失败？** 用 `channel` 分开两类事件，用 `trace_id` 串起来。借鉴 Log4j 的事件分级、集中配置与 MDC 上下文，按运行环境选现有工具。

## 何时做设计

- **Track 0** 的一次性脚本、微型工具或明确微改保持简洁输出。已有服务内的微改遵守原有入口与脱敏策略，不引入日志框架。
- **普通小型 Prototype** 可以只保留必要结果与错误。禁止刷屏、泄密和把临时调试输出留在正式业务代码中。
- **中大型项目、MVP、Production、Track 2 新项目或新核心模块**，任一命中就在架构评审时定方案，用户可点名 `$arch-design`。包括处于 Prototype 的 Track 2，设计可以很短。升档、已有架构缺项时在本轮 Plan 前补审，已有方案直接引用并核对差异。
- 设计稿至少写出关键业务事件及其唯一记录点、系统切面与慢阈值来源、ID 传播与清理、脱敏位置、输出格式和一条可验证的样例。没有 HTTP 的模块写任务入口。纯前端说明服务边界和允许上报的字段。

## 两条通道

| 通道 | 由谁记录 | 要记录什么 | 不记录什么 |
| --- | --- | --- | --- |
| `channel: "business"` | 拥有业务状态的用例在结果确定后记录一次 | `order.paid`、`sync.completed`、`quota.exceeded` 等关键事件。必带核心实体 ID、`result` 和最小关键上下文，如前后状态、处理条数、原因码 | 路由访问、函数进入退出、整份实体或请求 |
| `channel: "system"` | 入口中间件、任务包装器、依赖适配器和进程生命周期钩子 | 慢请求、4xx/5xx、外部依赖超时、启动与退出。按需带路由模板、状态码、耗时、依赖名和稳定错误码 | 普通成功请求、完整 URL、查询串、健康检查、静态资源和重复堆栈 |

业务函数不手写请求日志，不层层传 `logger`。两条通道使用独立 logger 或固定字段绑定，在输出端按 `channel` 分流、筛选。允许共用同一个 JSON 输出管道。`level` 表示严重度，与通道独立。

- `DEBUG` 仅在受控诊断时短期开启，仍需脱敏。`INFO` 记录正常业务跃迁、启动和退出。
- `WARN` 表示慢请求、4xx、业务受限或可恢复的依赖超时。`ERROR` 表示 5xx、最终失败或不可恢复的依赖异常。致命退出可用 `FATAL` 或 `CRITICAL`。
- 时间统一 UTC，耗时使用单调时钟计算毫秒。慢阈值来自接口预算或实测基线，按操作配置。例子中的耗时不构成全局阈值。

## 入口切面与 MDC 等价实现

1. HTTP、队列和定时任务入口创建本次 `request_id`，仅从可信、格式有效的上游继续 `trace_id`，否则新建。认证后才绑定可选的非敏感 `user_id`。启动与退出等无请求事件不用伪造 ID。
2. 将 ID 绑定到本次异步执行上下文。出站调用、投递任务时按协议传递允许的链路字段。消费者延续 trace，生成自己的 request ID。跨线程、进程和队列要显式恢复上下文，结束或异常时清理，不能把可变请求状态放在全局单例中。
3. 在统一切面拿到最终状态与耗时。**健康检查和静态资源一律静默**，可用聚合指标观察可用性。其余按 `5xx → 4xx → 慢 → 静默` 只发一条请求结论。未匹配路由用固定标识，匹配路由只用模板。关闭或降级框架逐条访问输出，检查反向代理与 SDK 是否重复打印。
4. 依赖超时由适配器记录依赖名、超时预算、结果和重试次数。多个层次只在一个边界记异常详情并正常传播错误。业务状态通过事务或幂等检查确定后才发成功事件，重试不重复发相同跃迁。

## 一次支付的两种视角

支付已确认，响应超过该接口的耗时预算。同一 `trace_id` 可定位到业务结果与系统慢点。如果响应及时，只保留第一条。

```jsonl
{"time":"2026-12-26T08:00:01.050Z","level":"info","channel":"business","event":"order.paid","order_id":"ord_demo","result":"success","from":"pending","to":"paid","request_id":"req_demo","trace_id":"trace_demo"}
{"time":"2026-12-26T08:00:01.060Z","level":"warn","channel":"system","event":"http.slow","route":"/orders/:id/pay","method":"POST","status":200,"duration_ms":1060,"request_id":"req_demo","trace_id":"trace_demo"}
```

## 按栈落地

**TypeScript / Node.js**。用 Pino 的 Child Logger 固定 `business`、`system`。入口 `AsyncLocalStorage.run(context, next)`，统一日志入口通过 `getStore()` 读取 ID。根 logger 设 `redact` 路径覆盖嵌套字段，子 logger 继承。Hono 等服务移除重复访问中间件。开发用 `pino-pretty`，生产输出逐行 JSON。Edge 可选 LogTape，先检查运行时上下文支持，必要时在每个请求入口绑定独立作用域。stdio MCP 的 stdout 留给协议，日志写 stderr。

**Python / FastAPI**。使用纯 ASGI 中间件，入口 `clear_contextvars()` 后 `bind_contextvars(...)`，在 `finally` 清理。structlog 首个 Processor 使用 `merge_contextvars`，再补字段、整理异常、集中脱敏，最后开发态 `ConsoleRenderer` 彩色显示、生产态 `JSONRenderer`。留意同步与异步边界的上下文隔离。Uvicorn 用 `--no-access-log` 或禁用 `uvicorn.access`，将必要的 `uvicorn.error` 和标准库日志接入同一脱敏链，保留真正的故障信号。

## 硬禁令与轻量验收

- 正式业务代码禁止散落的 `console.log` / `print`。禁止输出明文密码、API Key、Token、Cookie、Authorization、会话数据、完整请求体及响应体。
- 统一入口先对字段做白名单筛选，再递归脱敏嵌套结构、数组和大小写变体。异常文本、堆栈、路径、第三方日志也要处理。字段脱敏无法挽救已拼入消息的秘密，优先用固定事件名和错误码。脱敏先于开发显示、序列化和外送。
- 冒烟用合成数据。连续访问探活、资源和普通快速读请求应无访问行。触发一次业务跃迁和一次慢失败，核对通道与 ID，确认同一请求无双报。交错运行两个任务查串号，检查所有输出中均无脱敏探针原文。无需为此新建测试框架。
