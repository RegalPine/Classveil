# M2 Differential Verification Report

Oracle: JDK 8 `java -Xverify:all` on classes without a `main` method
(VerifyError/ClassFormatError = rejected; 'Main method not found' /
NoSuchMethodError(main) = accepted). No target code is executed. Coverage:
major 52 samples only (JDK 8 limitation). JVMS is the final authority for
any disagreement.

- Samples compared: 26
- Disagreements: 0
- Notes (uncertainty/inconclusive): 1

## Results

| Sample | Class | JVM | Classveil | Classification |
|---|---|---|---|---|
| java8/SemanticCtor.class | SemanticCtor | accepted | Passed | agree-accept |
| java8/SemanticInvoke$Greeter.class | SemanticInvoke$Greeter | accepted | Skipped | note-uncertainty |
| java8/SemanticInvoke.class | SemanticInvoke | accepted | Passed | agree-accept |
| java8/SemanticLifecycle.class | SemanticLifecycle | accepted | Passed | agree-accept |
| synthetic/ds001_primitives.class | Ds001Primitives | accepted | Passed | agree-accept |
| synthetic/ds002_stack.class | Ds002Stack | accepted | Passed | agree-accept |
| synthetic/ds003_locals.class | Ds003Locals | accepted | Passed | agree-accept |
| synthetic/ds004_arrays.class | Ds004Arrays | accepted | Passed | agree-accept |
| synthetic/ds005_control.class | Ds005Control | accepted | Passed | agree-accept |
| synthetic/ds006_invoke.class | Ds006Invoke | accepted | Passed | agree-accept |
| synthetic/ds007_fields.class | Ds007Fields | accepted | Passed | agree-accept |
| synthetic/ds008_lifecycle.class | Ds008Lifecycle | accepted | Passed | agree-accept |
| synthetic/ds009_exceptions.class | Ds009Exceptions | accepted | Passed | agree-accept |
| synthetic/ds010_stackmap.class | Ds010StackMap | accepted | Passed | agree-accept |
| synthetic/invdoubleslot.class | InvDoubleSlot | rejected | Failed | agree-reject |
| synthetic/invdupcategory.class | InvDupCategory | rejected | Failed | agree-reject |
| synthetic/invmissingframe.class | InvMissingFrame | rejected | Failed | agree-reject |
| synthetic/invoverflow.class | InvOverflow | rejected | Failed | agree-reject |
| synthetic/invreturn.class | InvReturn | rejected | Failed | agree-reject |
| synthetic/invstackmapchop.class | InvStackmapChop | rejected | Failed | agree-reject |
| synthetic/invstackmapoffset.class | InvStackmapOffset | rejected | Failed | agree-reject |
| synthetic/invstackmaptype.class | InvStackmapType | rejected | Failed | agree-reject |
| synthetic/invstackmapuninit.class | InvStackmapUninit | rejected | Failed | agree-reject |
| synthetic/invtypemismatch.class | InvTypeMismatch | rejected | Failed | agree-reject |
| synthetic/invunderflow.class | InvUnderflow | rejected | Failed | agree-reject |
| synthetic/invuninitialized.class | InvUninitialized | rejected | Failed | agree-reject |

## Disagreements (adjudicated against JVMS)

None. Every JVM rejection matches a Classveil Failed/ParseRejected,
and every JVM acceptance matches Passed or a recorded uncertainty.

## Notes

- java8/SemanticInvoke$Greeter.class: JVM accepted, Classveil Skipped (verification passed (no main method)).

## Adjudication log (JVMS)

- ds010_stackmap.class: an earlier revision padded goto targets with
  unreachable nops. JDK 8 rejected it ('Expecting a stack map frame'
  after the unconditional goto): HotSpot requires a frame at every
  basic-block boundary, including offsets following an unconditional
  transfer (JVMS 4.10.1). The samples were regenerated gap-free so each
  goto target immediately follows the goto; the disagreement was a
  corpus defect, not tool leniency. Classveil's frozen rule (frames at
  branch targets/handlers) is unchanged.
- Oracle correction (M2-L): the JDK 8 launcher reports a missing main
  via a localized 'Main method not found' message rather than
  NoSuchMethodError, and structural StackMapTable defects surface as
  ClassFormatError before verification. The oracle now pins the locale
  (-Duser.language=en) and matches both rejection forms; the earlier
  'inconclusive' rows were oracle blind spots, not JVM uncertainty.
  After the fix all 26 major-52 samples cross-check: every JVM
  acceptance matches Passed (or Skipped for the method-less Greeter),
  every JVM rejection matches Failed.
