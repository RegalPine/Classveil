# Classveil Class 文件版本支持矩阵

| 文档属性 | 内容 |
|---|---|
| 权威规范 | JRX-M1-003《Class 文件头与版本解析规范》 |
| 决策来源 | M1 实施计划冻结决策 1（M1-003 未钉死数值范围，由本矩阵登记） |
| 实现位置 | `crates/classveil-engine/src/classfile/version.rs` |
| 状态 | M1 生效 |

## 1. 支持策略（冻结）

| 项 | 策略 |
|---|---|
| 识别范围 | major 45–70（Java 1.1 – Java 26 映射表集中管理） |
| 完整支持范围 | major 45–69（Java 1.1 – Java 25） |
| major ≥ 70 或 < 45 | `UnsupportedVersion`（CV-ENG-VER-001）明确拒绝，不套用已知版本规则 |
| major ≥ 56 的 minor | 必须为 0 或 65535，否则 `InvalidMinorVersion`（CV-ENG-VER-002） |
| major 45–55 的 minor | 允许任意值，原样保留 |
| Preview（minor 65535 且 major ≥ 56） | 正常解析 + Preview 标记 + Warning 诊断（CV-VAL-VER-002） |
| 版本上下文 | 单次解析内不可变（M1-ADR-032） |

## 2. 特性版本门

| 特性 | 最低 major | 依据 |
|---|---:|---|
| MethodHandle / MethodType / InvokeDynamic（Tag 15/16/18） | 51 | Java 7 |
| BootstrapMethods 属性 | 51 | Java 7 |
| Module / Package（Tag 19/20）、Module/ModulePackages/ModuleMainClass 属性 | 53 | Java 9 |
| Dynamic（Tag 17）、NestHost / NestMembers 属性 | 55 | Java 11 |
| Record 属性 | 60 | Java 16 |
| PermittedSubclasses 属性 | 61 | Java 17 |
| Signature、注解系、LocalVariableTypeTable、EnclosingMethod | 49 | Java 5 |
| StackMapTable | 50 | Java 6 |
| MethodParameters、TypeAnnotations 系 | 52 | Java 8 |

## 3. 支持级别与测试证据（JRX-M1-003 §6.2）

支持级别必须由测试证据确定，不能仅凭 Parser 存在声明支持。

| 版本 | 声明级别 | 证据 |
|---|---|---|
| Java 8（52） | L4 Fully Supported | 本地 javac 1.8.0_202 真实编译样本 + Golden + javap 差分 |
| Java 1.1–7（45–51） | L2/L3 | 人工构造样本（synthetic）+ 版本门测试 |
| Java 9–25（53–69） | L2/L3 | 人工构造样本（含 Module/Nestmates/Record/Sealed/Preview 特性）+ 版本门测试 |
| Java 26（70） | L0 Recognized | 识别但拒绝解析 |

已知限制：本地仅有 JDK 8，Java 11/17/21/25 的真实编译器样本待多 JDK 语料扩充
（登记于 M1 验收报告已知问题，不阻塞 M1）。

## 4. 变更记录

| 日期 | 变更 |
|---|---|
| M1 实施 | 首次冻结支持范围 45–69、识别范围 45–70 与特性版本门 |