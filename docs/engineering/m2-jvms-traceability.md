# M2 JVMS 追踪矩阵（JVM-SEM-*）

依据：JRX-M2-010 §21 M2-DEL-011（JVM Specification Traceability Matrix）。
每项语义能力映射到 JVMS 条款、实现位置与验证证据。JVMS 为最终权威。

| 编号 | 语义能力 | JVMS 条款 | 实现 | 验证证据 |
|---|---|---|---|---|
| JVM-SEM-001 | 验证类型格（Top/Integer/Float/Long/Double/Null/Object/UninitializedThis/Uninitialized/ReturnAddress） | 4.10.1.2 | semantic/types/verification_type.rs | types 单元测试；m3_contract item10 |
| JVM-SEM-002 | 类型可赋值性（primitive 精确、null 引用规则、引用层次） | 4.10.1.2 | semantic/types/compatibility.rs | 兼容矩阵全组合测试；m3_contract item4 |
| JVM-SEM-003 | 数组协变与固定超类（Object/Cloneable/Serializable） | 4.10.1.2 | semantic/types/compatibility.rs | 数组规则测试 |
| JVM-SEM-004 | 类型合并（超类链 LCA， locals/stack 域差异） | 4.10.1.4 | semantic/types/merge.rs | merge 矩阵测试 |
| JVM-SEM-005 | 类层次 open-world Unknown 策略 | 4.10.1.2 | semantic/types/hierarchy.rs | Unknown 策略测试；DS-006 |
| JVM-SEM-006 | 操作数栈 category 1/2 与 slot 计量 | 2.6.1 | semantic/stack.rs | 不变量 B；operand_stack fuzz |
| JVM-SEM-007 | dup/dup_x1/dup_x2/dup2/dup2_x1/dup2_x2/swap/pop/pop2 全形式 | 6.5 | semantic/stack.rs | dup 全排列测试；DS-002 |
| JVM-SEM-008 | 局部变量双槽与四种覆盖场景 | 2.6.1 | semantic/locals.rs | 双槽四覆盖测试；local_ops fuzz |
| JVM-SEM-009 | iinc / wide 局部指令 | 6.5 | semantic/evaluator.rs | DS-003 |
| JVM-SEM-010 | 初始帧（static/instance/<init> UninitializedThis，Object.<init> 豁免） | 4.10.1.9 | semantic/frame/state.rs | 初始帧矩阵测试 |
| JVM-SEM-011 | 异常处理器入口帧（输入 locals + 单异常引用，catch 0 → Throwable） | 4.10.1.9 | semantic/frame/state.rs | 异常帧测试；DS-009 |
| JVM-SEM-012 | 指令语义分类与契约（19 类、9 字段） | 6.5 | semantic/instruction/registry.rs | 全 202 opcode 定义核对 |
| JVM-SEM-013 | 固定栈效果（常量/算术/转换/比较/分支/返回/监视） | 6.5 | semantic/effect.rs | 效果矩阵测试；type_compat fuzz |
| JVM-SEM-014 | 描述符驱动字段访问 | 6.5 get/putfield/static | semantic/effect.rs + evaluator.rs | DS-007 |
| JVM-SEM-015 | 五种方法调用（receiver/参数/返回，invokeinterface count） | 6.5 invoke* | semantic/evaluator.rs | DS-006 |
| JVM-SEM-016 | invokedynamic 调用点描述符（不执行 BSM） | 6.5 invokedynamic | semantic/effect.rs | DS-006；javac Lambdas |
| JVM-SEM-017 | ldc/ldc_w/ldc2_w 常量池类型映射（含 condy ≥55） | 6.5 ldc* | semantic/effect.rs | ldc 测试；condy 版本门 |
| JVM-SEM-018 | 对象生命周期 new → Uninitialized(offset) | 4.10.1.9 | semantic/evaluator.rs | DS-008 |
| JVM-SEM-019 | invokespecial <init> 初始化转换与别名全量替换 | 4.10.1.9 | semantic/evaluator.rs | new+init 别名替换测试 |
| JVM-SEM-020 | 构造方法 super()/this() 规则与 uninitializedThis 限制 | 4.10.1.9 | semantic/evaluator.rs | 构造方法测试；javac SemanticCtor |
| JVM-SEM-021 | checkcast/instanceof 引用约束 | 6.5 | semantic/evaluator.rs | DS-008 |
| JVM-SEM-022 | 数组创建 newarray/anewarray/multianewarray | 6.5 | semantic/evaluator.rs | DS-004 |
| JVM-SEM-023 | 数组读写动态组件类型 | 6.5 | semantic/evaluator.rs | DS-004 |
| JVM-SEM-024 | 控制后继（条件双后继/switch 多后继/return/throw） | 6.5 | semantic/evaluator.rs | DS-005 |
| JVM-SEM-025 | StackMapTable 累积偏移与七帧型重建 | 4.7.1.6 | semantic/stackmap.rs | DS-010；不变量 D |
| JVM-SEM-026 | verification_type_info 语义映射（Object CP 解析、Uninitialized 指向 new） | 4.7.1.6.1 | semantic/stackmap.rs | 非法 CP/Uninitialized 测试 |
| JVM-SEM-027 | 声明帧与推导帧可赋值性对照 | 4.10.1.4 | semantic/stackmap.rs | compare_frame 测试；DS-012 |
| JVM-SEM-028 | 版本规则（≥51 强制帧、50 有表验证、≤49 无帧验证） | 4.7.1.6 | semantic/stackmap.rs + validation.rs | 版本策略测试 |
| JVM-SEM-029 | 最小 worklist 帧传播（单对 merge，预算约束） | 4.10.1 | semantic/validation.rs | join point 测试；资源预算测试 |
| JVM-SEM-030 | 验证状态聚合（Failed>Unsupported>Incomplete>Passed>Skipped） | JRX-M2-009 §17 | semantic/validation.rs | 聚合五规则测试；m3_contract item7/8 |
| JVM-SEM-031 | 三模式（Strict/Standard/BestEffort）资源安全一致 | JRX-M2-009 §4 | semantic/validation.rs | 三模式一致性测试 |
| JVM-SEM-032 | 失败原子性（求值不污染输入帧） | JRX-M2-010 不变量 A | semantic/evaluator.rs | 不变量 A；frame_transition fuzz |
| JVM-SEM-033 | Legacy jsr/jsr_w/ret 建模但 Unsupported | 6.5（历史） | semantic/instruction/registry.rs | DS-011 |
| JVM-SEM-034 | Unknown/Unsupported 不伪装非法 | JRX-M2-001 §16.3 | semantic/error.rs | uncertainty 测试；m3_contract item8 |

## 规范示例修正记录

- M2-004 §5.5 局部变量覆盖示例与 JVMS 2.6.1 冲突：实现按 JVMS 修正（覆盖使被覆盖槽失效，
  而非保留旧值），已在 locals.rs 注释登记。
- 类型合并 LCA：接口仅参与可赋值性，合并取超类链最近公共祖先（JVMS 4.10.1.4），
  String+StringBuilder → Object（非 CharSequence）。

## 差分裁定记录

- ds010_stackmap：早期样本在 goto 后填充不可达 nop，JDK 8 拒绝（HotSpot 要求基本块边界帧，
  JVMS 4.10.1）。已重生成无间隙样本；属样本缺陷，非工具宽纵。详见 m2-differential-report.md。
- 差分 oracle 盲区修正（M2-L）：JDK 8 launcher 对无 main 类输出本地化 "Main method not found"
  （非 NoSuchMethodError），结构性 StackMapTable 缺陷以 ClassFormatError（非 VerifyError）呈现。
  修正后 26 个 major 52 样本全部交叉对照（接受 ↔ Passed/Skipped，拒绝 ↔ Failed），0 未解释分歧。