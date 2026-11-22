# M2 JVM Semantic Foundation 验收报告（M2 Acceptance Report）

依据：JRX-M2-010 §20（四类验收）、§21（M2-DEL-001～014）、JRX-PLAN-001 §5.4。
验收口径：**本地 Verified + Conditional Go**（KI-001：远程 CI 未运行，三平台 Not Run）。
本报告与全部证据归档于提交 12（M2-L）。

## 1. 验收环境

| 字段 | 值 |
|---|---|
| 日期 | 2026-11-22 |
| 环境 | macOS 26.6.2，Apple M1（aarch64-apple-darwin） |
| 工具链 | stable rustc 1.99.1；MSRV 1.88.0 check；nightly 1.97.0 + cargo-fuzz 0.13.1（仅 fuzz） |
| 差分 oracle | 本地 JDK 1.8.0_202（`java -Xverify:all`，不执行目标代码） |
| fixture 编译 | javac 1.8.0_202（major 52） |
| 依赖 | 未新增任何 crate 依赖（冻结决策 9）；serde/serde_json 仅扩展现有用途 |

## 2. 工作包完成记录（12 提交）

| 提交 | 哈希 | 内容 |
|---|---|---|
| M2-A | 47c08cd | 骨架 + 输入适配 + 诊断/错误/预算（CV-SEM 码表、SemanticLimits） |
| M2-B | e5c0130 | Verification Type System + ClassHierarchy + 兼容/merge |
| M2-C | 4716305 | Operand Stack（dup 全形式）+ Local Variable（双槽四覆盖） |
| M2-D | 802cf51 | Frame State + Method Context + 初始/异常帧 |
| M2-E | b6afb9d | Instruction Semantic Registry（202 标准 opcode、19 类、9 字段契约） |
| M2-F | e413ecd | Stack Effect Resolver + Evaluator I（固定规则） |
| M2-G | c1bb4ca | Evaluator II（描述符驱动）+ 对象生命周期 |
| M2-H | ab8250f | StackMapTable 七帧型语义重建与对照 |
| M2-I | 0668109 | V0–V9 Semantic Validator + 最小 worklist 传播 + Facade |
| M2-J | ec91fd8 | M2 Corpus（27 样本 DS-001～012）+ 9 份语义 Golden |
| M2-K | a819ab4 | JDK 8 差分 + 不变量 A–E 属性测试 + 变异扫描 |
| M2-L | （本提交） | 6 Fuzz target + 性能基线 + M3 Contract + 验收归档 |

实现规模：`crates/classveil-engine/src/semantic/` 共 10,391 行（含单元测试），
全部 `#![forbid(unsafe_code)]`（engine crate 级继承）。

## 3. 验收门槛逐项核对（M2-010 §20）

### 3.1 架构验收（§20.1）

| 门槛 | 结论 | 证据 |
|---|---|---|
| M2 总体架构建立 | ✅ | semantic/ 12 模块树（mod/input/types/stack/locals/frame/instruction/effect/evaluator/stackmap/validation/diagnostics），落点 engine 内（TECH-003 冻结 7 Crate 不变） |
| 各模型职责清晰 | ✅ | 类型/栈/局部/帧/指令/效果/求值/StackMap/验证分层；architecture-check.py 通过 |
| Engine 内部依赖方向符合架构 | ✅ | semantic 仅消费 M1 公共模型与 infrastructure 诊断；不反向依赖；architecture-check.py 通过 |
| Verification Type 统一 | ✅ | 全子系统单一 `VerificationType`（types/），M1 结构类型仅在 stackmap 重建边界转换 |
| Frame State 统一 | ✅ | `FrameState`/`FrameSnapshot` 唯一帧模型；求值/传播/StackMap 对照共用 |
| Evaluator 与 Validator 分离 | ✅ | evaluator.rs（单指令语义）与 validation.rs（V0–V9 编排）独立；m3_contract item9 |
| StackMapTable 与 Frame State 正确集成 | ✅ | `to_frame_snapshot`/`compare_frame`；DS-010 七帧型样本 + invstackmap* 非法家族 |
| M3 接口边界明确 | ✅ | m2-m3-contract.md 冻结十项 + tests/m3_contract.rs 11 测试通过 |

### 3.2 功能验收（§20.2）

| 门槛 | 结论 | 证据 |
|---|---|---|
| 受支持 Opcode 全覆盖 | ✅ | 202 标准 opcode 语义定义存在性 + 契约表驱动核对（M2-E 测试）；jsr/ret 建模但 Unsupported（冻结决策 3） |
| Stack 操作完整覆盖 | ✅ | dup/dup_x1/dup_x2(2)/dup2(2)/dup2_x1(2)/dup2_x2(4)/swap/pop2(2) 全合法形式 + Category 约束 + 下溢/溢出拒绝（M2-C） |
| Local Variable 双槽位正确 | ✅ | 双槽写入/读取、四种覆盖场景、iinc、孤立 SecondSlot 拒绝（M2-C；M2-004 §5） |
| Verification Type 完整覆盖 | ✅ | 10 种类型 + 兼容矩阵全组合 + merge 矩阵 + Unknown 四不得（M2-B） |
| Stack Effect 完整覆盖 | ✅ | 固定规则全指令 + 描述符驱动（字段/五种 invoke/invokedynamic/ldc 含 condy 版本门/数组）（M2-F/G） |
| Frame Transition 正确 | ✅ | 初始帧矩阵、正常/异常后继、失败原子性（不变量 A）、汇合单对 merge（M2-D/F/I） |
| 构造方法语义正确 | ✅ | new→Uninitialized(offset)、<init> 别名全量替换、super()/this() 规则、uninitializedThis 限制；javac SemanticCtor/SemanticLifecycle + DS-008 |
| 方法调用语义正确 | ✅ | receiver/参数/返回类型检查、invokeinterface count 校验、invokedynamic 不执行 BSM；DS-006 + javac SemanticInvoke |
| 字段访问语义正确 | ✅ | Fieldref→NameAndType→descriptor 解析 + receiver/值类型检查；DS-007 |
| 异常状态语义正确 | ✅ | 异常帧保留输入 locals + 栈仅异常引用、catch_type=0→Throwable；DS-009 |
| StackMapTable 完整重建 | ✅ | 七帧型 + 累积偏移 + chop/append slot 展开 + Uninitialized 指向 new 校验 + 版本策略（Required/Optional/Legacy）；DS-010 + invstackmap* |
| Semantic Validation 完整运行 | ✅ | V0–V9 流水线、三模式、五状态聚合（Failed>Unsupported>Incomplete>Passed>Skipped）、类级报告；27 样本期望状态全匹配 |

### 3.3 质量验收（§20.3）

| 门槛 | 结论 | 证据 |
|---|---|---|
| Unit Tests 通过 | ✅ | workspace 400 passed / 0 failed / 2 ignored（debug 与 release 双 profile；ignored 为 M1/M2 性能基线 #[ignore]） |
| Component Tests 通过 | ✅ | semantic 各模块单元测试（类型矩阵/dup 全排列/双槽四覆盖/七帧型/聚合规则/三模式一致性） |
| Integration Tests 通过 | ✅ | tests/semantic_corpus.rs（27 样本全匹配）、semantic_golden.rs（9 份 JSON）、m3_contract.rs（11 测试） |
| Specification Tests 通过 | ✅ | M2-010 §5～§12 清单逐项落测试；JVMS 追踪矩阵 JVM-SEM-001～034（m2-jvms-traceability.md） |
| Differential Tests 完成 | ✅ | JDK 8 -Xverify:all 差分 26 个 major 52 样本，0 未解释分歧（m2-differential-report.md；ds010 语料缺陷与 oracle 盲区均已裁定登记） |
| Fuzz 达到约定门槛 | ✅ | 6 新 target 各 120s，累计 4,348,605 次执行，零崩溃/超时/OOM（m2-fuzz-report.md） |
| Performance Baseline 建立 | ✅ | PERF-001～010 实测归档（m2-performance-baseline.md，Instant harness，环境元数据齐全） |
| Regression Corpus 建立 | ✅ | tests/corpus/m2/（27 样本 + manifest 全量溯源）；M1 regression 不动；本次 fuzz 无新增崩溃样本 |
| CI 门禁配置完成 | ✅（本地定义） | ci.yml fuzz-smoke 覆盖全部 10 target；全门禁本地通过（§4）；远程运行待 KI-001 |

### 3.4 安全验收（§20.4）

| 门槛 | 结论 | 证据 |
|---|---|---|
| 不执行目标 Java 程序 | ✅ | 引擎纯字节码语义分析；差分 oracle 用无 main 类（加载+验证后即止，NoSuchMethodError/Main method not found），不执行任何目标代码 |
| 不加载目标 Class 到 JVM | ✅ | Classveil 自身不加载；差分仅 JDK 8 加载验证（oracle 侧，冻结决策 12 允许） |
| 不调用 Bootstrap Method | ✅ | invokedynamic 仅解析 InvokeDynamic CP 描述符，BSM 不执行（M2-G） |
| 无已知未受控内存增长 | ✅ | SemanticLimits（frames/iterations/worklist/AllocationBudget）+ fuzz rss_limit 2048MB 零 OOM |
| 无已知整数溢出路径 | ✅ | checked arithmetic（偏移累积/索引运算）；StackMap 偏移溢出拒绝（STACKMAP-001）；fuzz 零崩溃 |
| Frame Transition 失败原子性 | ✅ | 不变量 A：求值在克隆帧上进行，错误不污染输入（semantic_properties.rs 穷举 + 变异） |
| Unknown/Unsupported 状态保留 | ✅ | Unknown→Incomplete+META 诊断、jsr/ret 与旧式推断→Unsupported；绝不伪装 Passed/Failed（M2-B/I 测试） |

## 4. 质量门禁证据（提交 12 实测）

| 门禁 | 结果 |
|---|---|
| `cargo fmt --all -- --check` | PASS |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | PASS |
| `cargo test --workspace`（debug） | PASS：400 passed / 0 failed / 2 ignored |
| `cargo test --workspace --release` | PASS：400 passed / 0 failed / 2 ignored |
| `cargo doc --workspace --no-deps` | PASS |
| `cargo +1.88.0 check --workspace`（MSRV） | PASS |
| `python3 scripts/architecture-check.py` | PASS |
| `cargo deny --offline check` | PASS |
| `cargo audit --no-fetch --no-yanked` | PASS |
| M1 全部测试不回归 | PASS（M1 corpus/golden/差分/属性测试全绿） |

## 5. 交付物对照（M2-010 §21，M2-DEL-001～014）

| 编号 | 交付物 | 落点 | 状态 |
|---|---|---|---|
| M2-DEL-001 | JVM Semantic Model | semantic/{types,stack,locals,frame} | ✅ 提交 2–4 |
| M2-DEL-002 | Instruction Semantic Registry | semantic/instruction/（202 opcode、19 类、9 字段） | ✅ 提交 5 |
| M2-DEL-003 | Operand Stack Model | semantic/stack.rs | ✅ 提交 3 |
| M2-DEL-004 | Local Variable Model | semantic/locals.rs | ✅ 提交 3 |
| M2-DEL-005 | Verification Type System | semantic/types/（含 BuiltinHierarchy 最小 JDK 核心索引） | ✅ 提交 2 |
| M2-DEL-006 | Stack Effect Resolver | semantic/effect.rs（固定 + 描述符驱动） | ✅ 提交 6–7 |
| M2-DEL-007 | Frame State Model | semantic/frame/（FrameState/FrameSnapshot/MethodContext） | ✅ 提交 4 |
| M2-DEL-008 | StackMapTable Resolver | semantic/stackmap.rs（七帧型重建 + compare_frame） | ✅ 提交 8 |
| M2-DEL-009 | Semantic Validator | semantic/validation.rs（V0–V9 + Facade） | ✅ 提交 9 |
| M2-DEL-010 | M2 Test Suite | 单元测试 + semantic_corpus/golden/properties/m3_contract/perf + 6 fuzz target | ✅ 提交 10–12 |
| M2-DEL-011 | JVMS Traceability Matrix | docs/engineering/m2-jvms-traceability.md（JVM-SEM-001～034） | ✅ 提交 12 |
| M2-DEL-012 | Semantic Regression Corpus | tests/corpus/m2/（27 样本 DS-001～012 + manifest 溯源） | ✅ 提交 10 |
| M2-DEL-013 | M2 Performance Baseline | docs/engineering/m2-performance-baseline.md（PERF-001～010） | ✅ 提交 12 |
| M2-DEL-014 | M3 Contract Definition | docs/engineering/m2-m3-contract.md + tests/m3_contract.rs（十项） | ✅ 提交 12 |

## 6. 关键决策与缺陷记录

1. **ds010_stackmap 差分分歧（M2-K）**：JDK 8 拒绝 goto 后不可达 nop 布局
   （"Expecting a stack map frame"）。按 JVMS 4.10.1（HotSpot 要求每个基本块
   边界有帧）裁定为**语料缺陷**，重生成无间隙布局；引擎冻结规则不变。
2. **差分 oracle 盲区修正（M2-L）**：JDK 8 launcher 对无 main 类输出本地化
   "Main method not found"（而非 NoSuchMethodError），结构性 StackMapTable
   缺陷以 ClassFormatError（而非 VerifyError）呈现。修正后 26 样本全部
   交叉对照：JVM 接受 ↔ Passed（Greeter 无方法 → Skipped 为唯一合理 note），
   JVM 拒绝 ↔ Failed。裁定日志见 m2-differential-report.md。
3. **规范文档与 JVMS 冲突 2 处**（M2-004 §5.5 覆盖语义、merge LCA）按 JVMS
   为准实现，登记于 m2-jvms-traceability.md 修正记录。
4. **M1/M2 边界事实**：StackMapTable 为 Code 嵌套属性；M1 解析期已拒绝
   major 52 的 Dynamic 常量（condy 版本门在 effect 层直接验证）；M1 对坏
   StackMap 偏移仅记 VAL-CODE-002 诊断不拒绝解析（语义层判 Failed）。
5. M2 期间引擎自身未发现缺陷；fuzz 4.3M 次执行零崩溃，无新增 regression。

## 7. 已知问题清单

| 编号 | 问题 | 影响与处置 |
|---|---|---|
| KI-001（沿用） | 远程 CI 未运行，Windows/Linux/macOS 三平台 Not Run | M2 验收 = 本地 Verified + Conditional Go；推送后补三平台证据转正式 Accepted |
| M2-KI-001 | 类层次索引为最小 JDK 核心集（冻结决策 2） | 索引外引用类型 → Unknown/Incomplete（Standard 模式合法状态，不阻塞）；完整 JDK 元数据索引为后续工作 |
| M2-KI-002 | 差分仅覆盖 major 52（JDK 8 限制）；多 JDK 真实语料未扩充 | 与 M1-KI-002 合并跟踪；major ≥ 53 语义由 JVMS 条款 + 合成样本覆盖 |
| M2-KI-003 | jsr/ret 与 major ≤ 50 旧式类型推断验证 Unsupported | 显式声明（UNS-001），不伪造通过；ReturnAddress 仅存在于类型模型 |
| M2-KI-004 | 不做 CFG/SSA/固定点框架（M3）、不做源码恢复（M4） | validation 内私有最小 worklist 仅供 StackMap 对照；M3 Contract 已冻结交接接口 |

## 8. Exit Criteria 核对（JRX-PLAN-001 §5.4）

- [x] 声明范围内全部指令具备语义定义与栈效果，测试覆盖达标（202 opcode 定义核对 + 效果矩阵；jsr/ret 显式 Unsupported）。
- [x] Frame 状态传播与验证正确，long/double 双槽、分支合并、异常处理器入口语义正确（双槽四覆盖 + 单对 merge + 异常帧测试；不变量 A–E）。
- [x] StackMapTable 验证与主流 JDK 编译产物一致（JDK 8 -Xverify:all 差分 26 样本 0 未解释分歧；七帧型重建 + javac 产物对照）。
- [x] 非法字节码产生结构化诊断而非 panic（DS-012 非法家族 + 变异扫描 + fuzz 4.3M 次零崩溃）。
- [x] 对象构造（new/dup/invokespecial）、方法调用、返回语义正确处理（DS-006/008 + javac fixtures + 别名全量替换测试）。
- [x] 按 JRX-M2-010 完成测试与验收归档（本报告 + m2-fuzz-report.md + m2-performance-baseline.md + m2-differential-report.md + m2-jvms-traceability.md + m2-m3-contract.md；本地 Verified + Conditional Go，与 M0/M1 同口径）。

保留条件：远程 CI 三平台证据（KI-001）补齐后转正式 Accepted。

## 9. 结论与 M3 准入

**M2 阶段验收结论：Verified（本地）+ Conditional Go。**

代码实现、测试执行与验收记录均有证据（§3～§5），满足 M2-010 §20.5
"Engineering Complete" 的本地口径；正式 Accepted 待 KI-001 关闭。

M3（Dataflow / CFG / Fixed-Point）准入条件已满足：
- M2→M3 冻结接口（VerificationType/FrameState/FrameSnapshot/语义查询/
  StackEffect/单对 merge/ValidationResult）经 m2-m3-contract.md 与
  tests/m3_contract.rs 十项验证；
- M3 无需重新解析字节码、无需复制类型系统、可在 M2 帧模型上构建公共
  CFG 与固定点框架；
- Unknown/Unsupported 语义保留约定已写入 Contract，M3 不得将不确定性
  静默转为确定结论。