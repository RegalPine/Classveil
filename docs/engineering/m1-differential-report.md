# M1 差分测试报告（javap 交叉对照）

依据 JRX-M1-009 §14：差分测试为辅助验证，JVMS 为最终依据。
工具：javap（本地 JDK 8）vs classveil-engine dump_class。
样本：tests/corpus/java8 全部 22 个真实编译样本。

对照项：major/minor 版本、类访问标志、this/super 类名、常量池计数、
字段/方法名称+描述符集合、逐方法指令 (offset, mnemonic) 序列
（wide 指令按 javap 的 `*_w` 记法归一化）。

## 结果：22/22 样本全部一致，无未解释差异。
