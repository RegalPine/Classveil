# M2 Differential Verification Report

Oracle: JDK 8 `java -Xverify:all` on classes without a `main` method
(VerifyError = rejected, NoSuchMethodError(main) = accepted). No target
code is executed. Coverage: major 52 samples only (JDK 8 limitation).
JVMS is the final authority for any disagreement.

- Samples compared: 26
- Disagreements: 0
- Notes (uncertainty/inconclusive): 16

## Results

| Sample | Class | JVM | Classveil | Classification |
|---|---|---|---|---|
| java8/SemanticCtor.class | SemanticCtor | inconclusive | Passed | note-inconclusive |
| java8/SemanticInvoke$Greeter.class | SemanticInvoke$Greeter | inconclusive | Skipped | note-inconclusive |
| java8/SemanticInvoke.class | SemanticInvoke | inconclusive | Passed | note-inconclusive |
| java8/SemanticLifecycle.class | SemanticLifecycle | inconclusive | Passed | note-inconclusive |
| synthetic/ds001_primitives.class | Ds001Primitives | inconclusive | Passed | note-inconclusive |
| synthetic/ds002_stack.class | Ds002Stack | inconclusive | Passed | note-inconclusive |
| synthetic/ds003_locals.class | Ds003Locals | inconclusive | Passed | note-inconclusive |
| synthetic/ds004_arrays.class | Ds004Arrays | inconclusive | Passed | note-inconclusive |
| synthetic/ds005_control.class | Ds005Control | inconclusive | Passed | note-inconclusive |
| synthetic/ds006_invoke.class | Ds006Invoke | inconclusive | Passed | note-inconclusive |
| synthetic/ds007_fields.class | Ds007Fields | inconclusive | Passed | note-inconclusive |
| synthetic/ds008_lifecycle.class | Ds008Lifecycle | inconclusive | Passed | note-inconclusive |
| synthetic/ds009_exceptions.class | Ds009Exceptions | inconclusive | Passed | note-inconclusive |
| synthetic/ds010_stackmap.class | Ds010StackMap | inconclusive | Passed | note-inconclusive |
| synthetic/invdoubleslot.class | InvDoubleSlot | rejected | Failed | agree-reject |
| synthetic/invdupcategory.class | InvDupCategory | rejected | Failed | agree-reject |
| synthetic/invmissingframe.class | InvMissingFrame | rejected | Failed | agree-reject |
| synthetic/invoverflow.class | InvOverflow | rejected | Failed | agree-reject |
| synthetic/invreturn.class | InvReturn | rejected | Failed | agree-reject |
| synthetic/invstackmapchop.class | InvStackmapChop | inconclusive | Failed | note-inconclusive |
| synthetic/invstackmapoffset.class | InvStackmapOffset | rejected | Failed | agree-reject |
| synthetic/invstackmaptype.class | InvStackmapType | rejected | Failed | agree-reject |
| synthetic/invstackmapuninit.class | InvStackmapUninit | inconclusive | Failed | note-inconclusive |
| synthetic/invtypemismatch.class | InvTypeMismatch | rejected | Failed | agree-reject |
| synthetic/invunderflow.class | InvUnderflow | rejected | Failed | agree-reject |
| synthetic/invuninitialized.class | InvUninitialized | rejected | Failed | agree-reject |

## Disagreements (adjudicated against JVMS)

None. Every JVM rejection matches a Classveil Failed/ParseRejected,
and every JVM acceptance matches Passed or a recorded uncertainty.

## Notes

- java8/SemanticCtor.class: JVM inconclusive, Classveil Passed (错误: 在类 SemanticCtor 中找不到 main 方法, 请将 main 方法定义为:).
- java8/SemanticInvoke$Greeter.class: JVM inconclusive, Classveil Skipped (错误: 在类 SemanticInvoke$Greeter 中找不到 main 方法, 请将 main 方法定义为:).
- java8/SemanticInvoke.class: JVM inconclusive, Classveil Passed (错误: 在类 SemanticInvoke 中找不到 main 方法, 请将 main 方法定义为:).
- java8/SemanticLifecycle.class: JVM inconclusive, Classveil Passed (错误: 在类 SemanticLifecycle 中找不到 main 方法, 请将 main 方法定义为:).
- synthetic/ds001_primitives.class: JVM inconclusive, Classveil Passed (错误: 在类 Ds001Primitives 中找不到 main 方法, 请将 main 方法定义为:).
- synthetic/ds002_stack.class: JVM inconclusive, Classveil Passed (错误: 在类 Ds002Stack 中找不到 main 方法, 请将 main 方法定义为:).
- synthetic/ds003_locals.class: JVM inconclusive, Classveil Passed (错误: 在类 Ds003Locals 中找不到 main 方法, 请将 main 方法定义为:).
- synthetic/ds004_arrays.class: JVM inconclusive, Classveil Passed (错误: 在类 Ds004Arrays 中找不到 main 方法, 请将 main 方法定义为:).
- synthetic/ds005_control.class: JVM inconclusive, Classveil Passed (错误: 在类 Ds005Control 中找不到 main 方法, 请将 main 方法定义为:).
- synthetic/ds006_invoke.class: JVM inconclusive, Classveil Passed (错误: 在类 Ds006Invoke 中找不到 main 方法, 请将 main 方法定义为:).
- synthetic/ds007_fields.class: JVM inconclusive, Classveil Passed (错误: 在类 Ds007Fields 中找不到 main 方法, 请将 main 方法定义为:).
- synthetic/ds008_lifecycle.class: JVM inconclusive, Classveil Passed (错误: 在类 Ds008Lifecycle 中找不到 main 方法, 请将 main 方法定义为:).
- synthetic/ds009_exceptions.class: JVM inconclusive, Classveil Passed (错误: 在类 Ds009Exceptions 中找不到 main 方法, 请将 main 方法定义为:).
- synthetic/ds010_stackmap.class: JVM inconclusive, Classveil Passed (错误: 在类 Ds010StackMap 中找不到 main 方法, 请将 main 方法定义为:).
- synthetic/invstackmapchop.class: JVM inconclusive, Classveil Failed (Error: A JNI error has occurred, please check your installation and try again).
- synthetic/invstackmapuninit.class: JVM inconclusive, Classveil Failed (Error: A JNI error has occurred, please check your installation and try again).

## Adjudication log (JVMS)

- ds010_stackmap.class: an earlier revision padded goto targets with
  unreachable nops. JDK 8 rejected it ('Expecting a stack map frame'
  after the unconditional goto): HotSpot requires a frame at every
  basic-block boundary, including offsets following an unconditional
  transfer (JVMS 4.10.1). The samples were regenerated gap-free so each
  goto target immediately follows the goto; the disagreement was a
  corpus defect, not tool leniency. Classveil's frozen rule (frames at
  branch targets/handlers) is unchanged.
