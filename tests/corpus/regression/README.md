# Regression Corpus

已修复解析缺陷的最小复现样本（JRX-M1-009 §17，M1-ADR-100）。

每个样本必须在 `../manifest.json` 登记：来源、SHA-256、发现时间、缺陷编号、
修复版本与预期行为。Fuzz 发现的崩溃样本经确认后进入本目录。

当前样本：

| 样本 | 缺陷 | 发现方式 | 修复 |
|---|---|---|---|
| lvt_scope_overflow.class | M1-DEF-001：LVT 作用域诊断消息中 u16 加法溢出（debug panic） | length-field bombardment 变异测试（2026-11-22） | validation.rs 改用 u32 算术 |
| fz_m3_cfg_builder_degenerate_code.class | M3-DEF-001：CFG leader 分区对退化空 Code 的 `end_index - 1` 减法下溢（debug panic） | cargo-fuzz cfg_builder FZ-001（2026-11-23） | cfg_builder.rs 改 checked_sub + Unsupported 诊断 |
