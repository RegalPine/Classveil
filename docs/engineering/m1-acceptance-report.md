# M1 Java Class Foundation 验收报告（M1 Acceptance Report）

依据：JRX-M1-009《Class Foundation 测试与验收规范》§20–21、JRX-PLAN-001 §4.4。
本报告记录真实执行结果；Not Run / Blocked 不标记为 Passed（与 M0 报告同口径）。

## 1. 验收环境

| 字段 | 值 |
|---|---|
| 日期 | 2026-11-22 |
| 环境 | macOS 26.6.2，Apple M1（aarch64-apple-darwin） |
| Toolchain | rustc 1.99.1 (58cf8f9c3 2026-10-13)，rust-toolchain.toml 固定 |
| MSRV 验证工具链 | 1.88.0 |
| Fuzz 工具链 | cargo-fuzz 0.13.1 + nightly 1.97.0（workspace exclude 隔离） |
| Java 工具链 | javac/javap 1.8.0_202（本地 JDK 8） |
| 依赖检查工具 | cargo-deny 0.20.2、cargo-audit 0.22.2 |
| 验收代码 | M1 提交 1–9（c0b8412…bb243ab）及本报告所在提交 10 |

## 2. 工作包完成记录（10 提交）

| 工作包 | 提交 | 状态 | 说明 |
|---|---|---|---|
| M1-A/B 骨架 + BinaryReader + Limits + Diagnostics | c0b8412 | Verified | ClassReader 大端安全读取、sub_reader 长度隔离、ParseLimits/AllocationBudget、诊断收集器 |
| M1-C Header & Version | c739998 | Verified | Magic 精确验证、版本评估（45–69 支持/70 识别）、Preview 标记；class-version-support.md 冻结 |
| M1-D Constant Pool | 0737734 | Verified | 17 Tag 全覆盖、双槽幻影、严格 MUTF-8（含 CESU-8 代理对）、版本门、原始 bits |
| M1-E Structure + Descriptor | 68608db | Verified | ClassFile/FieldInfo/MethodInfo/类型化访问标志、描述符 AST 严格语法、通用属性框架 |
| M1-F Attribute 全表 | a422961 | Verified | KnownAttribute 26 变体、Owner 矩阵、重复/版本约束、未知属性原样保留、区域完整消费 |
| M1-G Code + 字节码 | b2153bc | Verified | Opcode Registry 205 定义（202 标准 + 3 保留）、对齐 switch、wide 全组合、边界映射 |
| M1-H Validator + Facade | 83445cf | Verified | 四层校验、CV-VAL 24 码全表、ClassParser/ParseOptions/ParseStatus、error-codes.md 登记 |
| M1-I Corpus | cbbe20b | Verified | 119 样本（23 javac 真实 + 96 合成/malformed/regression）、manifest 全量 SHA-256 溯源 |
| M1-I Golden + 差分 + 变异 | bb243ab | Verified | 46 份 Golden、javap 差分 22/22 一致、变异测试发现并修复 M1-DEF-001 |
| M1-I Fuzz + 性能 + CI + 归档 | 本报告提交 | Verified（本地） | 4 target 26,495,649 次运行无崩溃、性能基线归档、fuzz-smoke Job 定义 |

## 3. 验收门槛逐项核对（M1-009 §20）

### 3.1 功能门槛（§20.1）

| 验收项 | 实现/证据 | 状态 |
|---|---|---|
| Class Header 解析 | header.rs；Magic/截断/反序测试 | Passed |
| Constant Pool 全部受支持 Tag | constant_pool.rs 17 Tag；逐 Tag 表驱动测试 | Passed |
| Class/Field/Method 解析 | structure.rs；类/接口/抽象/枚举结构测试 | Passed |
| 标准 Attribute 解析 | attribute/ 26 类 KnownAttribute 全表测试 | Passed |
| Unknown Attribute 保留 | UnknownAttribute{name,raw,offset,length}；保留/剥离选项测试 | Passed |
| Code Attribute 解析 | code.rs；max_stack/max_locals/嵌套属性测试 | Passed |
| JVM 指令解码覆盖 | opcode.rs 0x00–0xC9 全部 202 标准指令 + 保留编码拒绝；全 opcode 表驱动测试 | Passed |
| Switch 指令解析 | tableswitch/lookupswitch 4 字节对齐 padding、low/high/npairs 校验测试 | Passed |
| Wide 指令解析 | wide 12 种可修饰指令全组合（含 iinc）测试 | Passed |
| Exception Table 解析 | 边界（start<end≤len、handler<len、catch_type）校验测试 | Passed |
| Instruction Boundary Map | InstructionBoundaryMap 二分查找、边界判定测试 | Passed |
| Class Validator | validation.rs 四层校验（Binary/Format/Reference/Structural） | Passed |
| Diagnostic / Validation Report | diagnostics.rs 五级分级 + CV-VAL 码表；ValidationReport 统计 | Passed |

### 3.2 正确性门槛（§20.2）

| 验收项 | 证据 | 状态 |
|---|---|---|
| 所有强制测试通过 | `cargo test --workspace`：229 passed / 0 failed（另 1 ignored 性能基线，release 显式运行通过）；`--release` 同数全过 | Passed |
| 所有受支持 Opcode 测试通过 | 全 opcode 覆盖表驱动测试（bytecode 模块） | Passed |
| 所有受支持标准 Attribute 测试通过 | 26 类 KnownAttribute 逐类测试 + corpus 真实样本覆盖 | Passed |
| 版本测试通过 | 45–69 支持/70 拒绝/Preview/非法 minor/特性版本门测试；class-version-support.md 矩阵 | Passed |
| 差分测试无未解释关键差异 | scripts/test/differential-javap.sh：22/22 Java 8 样本一致（m1-differential-report.md）；JDK8 javap 格式差异已逐项解释并归一化 | Passed |
| 回归测试全部通过 | regression/lvt_scope_overflow.class（M1-DEF-001）纳入 corpus 期望校验与 Golden | Passed |

### 3.3 安全门槛（§20.3）

| 验收项 | 证据 | 状态 |
|---|---|---|
| Fuzz 达到预定执行预算 | 4 target × 120s（实际各 121s），合计 26,495,649 次运行（m1-fuzz-report.md） | Passed |
| 无未修复 Panic | fuzz 0 崩溃；变异测试 >3000 字节翻转 + 全偏移截断扫描无 panic；M1-DEF-001 已修复并回归 | Passed |
| 无已知越界读取 | ClassReader 全部读取经剩余长度检查；sub_reader 长度隔离；`#![forbid(unsafe_code)]` | Passed |
| 无未检查整数溢出 | 分支目标 i64、诊断消息 u32 提升（M1-DEF-001 修复模式）；debug 断言全门禁运行 | Passed |
| 无无界内存分配 | AllocationBudget 256 MiB 贯穿解析；禁止按外部长度直接分配；length 轰炸测试验证预算生效 | Passed |
| 资源限制生效 | ParseLimits（32 MiB 文件/65535 CP/65535 code/64 注解深度/65536 switch cases）+ 预算耗尽测试 | Passed |
| 不执行目标 Java 代码 | 纯数据解析，无任何代码执行路径（架构约束，architecture-check PASS） | Passed |

### 3.4 工程门槛（§20.4）

| 验收项 | 证据 | 状态 |
|---|---|---|
| Workspace 构建成功 | `cargo check --workspace`、`cargo +1.88.0 check --workspace` exit 0 | Passed |
| CI 流水线成功 | ci.yml 六 Job（含新增 fuzz-smoke）YAML 验证 + 本地等价门禁全过；远程运行待 KI-001 | Implemented；远程 Not Run |
| Clippy 无未处理错误 | `cargo clippy --workspace --all-targets --all-features -- -D warnings` exit 0 | Passed |
| 测试数据可追溯 | manifest.json 每样本 sample_id/sha256/category/class_version/compiler/origin/source_fixture | Passed |
| 测试报告可复现 | build-corpus.sh / gen-synthetic-corpus.py 确定性生成；Golden 显式更新（CLASSVEIL_UPDATE_GOLDEN=1）；fuzz.sh/perf_baseline 可重跑 | Passed |
| 规范条款与测试用例追踪 | 测试模块文档头标注 JRX 条款；error-codes.md CV-ENG/CV-VAL 全表；DEL 对照见 §5 | Passed |

## 4. 质量门禁证据（提交 10 实测）

| 门禁 | 命令 | 结果 |
|---|---|---|
| Format | `cargo fmt --all -- --check` | exit 0 |
| Lint | `cargo clippy --workspace --all-targets --all-features -- -D warnings` | exit 0 |
| Test（debug） | `cargo test --workspace` | 229 passed / 0 failed / 1 ignored |
| Test（release） | `cargo test --workspace --release` | 229 passed / 0 failed / 1 ignored |
| 性能基线 | `cargo test --release -p classveil-engine --test perf_baseline -- --ignored` | 1 passed；m1-performance-baseline.md 归档 |
| Doc | `cargo test --workspace --doc`；`cargo doc --workspace --no-deps` | exit 0 |
| MSRV | `cargo +1.88.0 check --workspace` | exit 0 |
| Architecture | `python3 scripts/architecture-check.py` | RESULT: PASS |
| Dependency | `cargo deny --offline check` | advisories/bans/licenses/sources ok |
| Security | `cargo audit --no-fetch --no-yanked` | 0 vulnerabilities（66 crate）；yanked 检查需在线索引，离线跳过（KI-002 同口径） |
| Golden | `cargo test --workspace`（tests/golden.rs） | 46 份全一致 |
| 差分 | `scripts/test/differential-javap.sh` | 22/22 一致 |
| Fuzz | `scripts/test/fuzz.sh` | 4 target 预算完成，0 崩溃 |
| CI（远程） | GitHub Actions | Not Run（KI-001） |
| 跨平台（Windows/Linux） | 原生 Runner | Not Run（KI-001） |

性能摘要（Apple M1，release，详见 m1-performance-baseline.md）：
parse 中位数 7.2 µs / P95 97.4 µs；validate 中位数 3.4 µs / P95 28.2 µs；
吞吐 33.7 MiB/s；52 KiB 大 Class（500 方法/4506 CP 项）20 次重复解析稳定（中位数 880 µs）。

## 5. 交付物对照（M1-009 §21.2，DEL-M1-001～015）

| 编号 | 交付物 | 落点 | 状态 |
|---|---|---|---|
| DEL-M1-001 | Class File Parser | classfile/parser.rs（ClassParser/ParseOptions/ParsedClass） | Delivered |
| DEL-M1-002 | BinaryReader | classfile/binary.rs（ClassReader） | Delivered |
| DEL-M1-003 | Class Header Model | classfile/header.rs + version.rs | Delivered |
| DEL-M1-004 | Constant Pool Model | classfile/constant_pool.rs | Delivered |
| DEL-M1-005 | Class Structure Model | classfile/structure.rs + descriptor.rs | Delivered |
| DEL-M1-006 | Attribute Model | classfile/attribute/（mod/simple/module/annotation/stackmap） | Delivered |
| DEL-M1-007 | Code Model | classfile/code.rs | Delivered |
| DEL-M1-008 | Instruction Model | classfile/bytecode/opcode.rs + instruction.rs | Delivered |
| DEL-M1-009 | Instruction Boundary Map | classfile/bytecode/instruction.rs（InstructionBoundaryMap） | Delivered |
| DEL-M1-010 | Class Validator | classfile/validation.rs | Delivered |
| DEL-M1-011 | Diagnostic Model | classfile/diagnostics.rs + error.rs | Delivered |
| DEL-M1-012 | Validation Report | classfile/validation.rs（ValidationReport） | Delivered |
| DEL-M1-013 | Test Corpus | tests/corpus/（119 样本 + manifest.json） | Delivered |
| DEL-M1-014 | Regression Corpus | tests/corpus/regression/（M1-DEF-001 样本 + README 登记） | Delivered |
| DEL-M1-015 | M1 Test Report | 本报告 + m1-differential-report.md + m1-fuzz-report.md + m1-performance-baseline.md | Delivered |

## 6. 关键决策与缺陷记录

| 项 | 内容 |
|---|---|
| 版本范围冻结 | 支持 major 45–69、识别至 70；minor 规则与特性版本门见 class-version-support.md（M1-003 未钉死，由实施计划冻结） |
| 已知属性扩展 | NestHost/NestMembers 补入 KnownAttribute 全表（M1-006 表外必要扩展，已登记） |
| JVMS 修正 1 | MethodHandle kind 5–7 允许 InterfaceMethodref（JVMS 4.4.8；javac 接口静态 lambda 真实样本触发） |
| JVMS 修正 2 | module-info super_class=0 合法（JVMS 4.1；ACC_MODULE 豁免） |
| M1-DEF-001 | LVT 范围诊断消息 u16 加法溢出（debug panic）→ u32 提升修复；变异测试发现，回归样本归档 |
| 依赖变更 | serde 新增 engine 消费方（仅 derive(Serialize)）；serde_json 为 engine dev-dep；libfuzzer-sys 仅 fuzz 隔离工程；deny 白名单无变更 |

## 7. 已知问题清单

| 编号 | 问题 | 影响 | 处理计划 |
|---|---|---|---|
| KI-001（沿用 M0） | GitHub 远端未配置，CI 未远程运行 | §20.4 CI 项与三平台验证 Not Run | 远端配置后触发 CI（含 fuzz-smoke），补齐证据后 M0/M1 转正式 Accepted |
| M1-KI-002 | 本地仅 JDK 8，Java 11/17/21/25 样本为确定性合成（origin=synthetic，L2/L3） | 兼容性矩阵证据级别受限，不影响结构正确性声明 | 多 JDK 真实语料扩充（不阻塞 M1/M2） |
| M1-KI-003 | cargo audit 离线 yanked 检查因本地索引缺项报错（非致命，exit 0） | 审计以 --no-yanked 离线运行 | CI 在线环境复核（与 KI-002 同口径） |
| M1-KI-004 | StackMapTable 仅帧结构解析，类型状态语义验证未做 | 属 M2 范围（JRX-M2-008），M1 明确不做 | M2 实现 |

## 8. Exit Criteria 核对（JRX-PLAN-001 §4.4）

- [x] 声明范围内 Class 版本解析正确，Golden Tests 通过
- [x] 常量池、结构、属性、Code、异常表解析与交叉引用校验通过
- [x] 指令解码覆盖声明范围全部 opcode，变长指令正确
- [x] 非法 Class 安全拒绝：无 panic、无无限内存分配、不执行目标代码
- [x] Fuzz 基础门禁通过（120s/target 预算）
- [x] 诊断可定位到文件偏移/Code Offset
- [x] 按 JRX-M1-009 完成测试与验收归档

## 9. 结论与 M2 准入

**M1 本地实施与验证完成（Implemented + Verified local）。** classfile 子系统按
M1-009 §22 十二步流水线全部落地：229 项自动化测试 + 46 份 Golden + 119 样本 Corpus +
javap 差分 22/22 + 26.5M 次 fuzz 运行零崩溃 + 性能基线归档，全量本地门禁通过。

**M1 正式 Accepted 的剩余条件**：远端 CI 运行成功（KI-001，与 M0 同一阻塞项）。
该条件不阻塞 M2 开发启动。

**M2 准入结论：有条件通过（Conditional Go）** —— 可启动 M2 JVM Semantic Foundation
（操作数栈/局部变量帧/验证类型系统/StackMapTable 语义验证）；KI-001 关闭后 M1 转为正式 Accepted。