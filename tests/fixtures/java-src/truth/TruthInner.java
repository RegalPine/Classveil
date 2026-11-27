/**
 * Ground-truth fixture for the constructors of a nested class (JLS 8.8.1, 8.1.3,
 * 8.5.1, JRX-M4-011 §6.5).
 * <p>
 * JLS 8.8.1 gives every constructor of an inner class a first parameter naming the
 * immediately enclosing instance, and the class file therefore states
 * {@code (LTruthInner;I)V} for what the source wrote as {@code Link(int span)}. The
 * body opens by storing that value into the {@code this$0} field the compiler added,
 * before the delegation JLS 8.8.7.1 puts first. Printing either half is a lie: the
 * field carries {@code ACC_SYNTHETIC} and is never declared, so the recovered class
 * named a symbol it does not have, and a caller had to hand over an instance the
 * source never mentioned.
 * <p>
 * {@link Box} is the control. A static nested class takes no enclosing instance, so
 * nothing here may be dropped from its declaration or from {@code new Box(2)}.
 * <p>
 * Compiled with {@code javac -g} (Java 8 target, no {@code -parameters}).
 */
public class TruthInner {
    private final String label;

    public TruthInner(String label) {
        this.label = label;
    }

    /** An inner class: both constructors take the enclosing instance. */
    public class Link {
        /** Copied into {@link #Link(int)} by JLS 8.7, folded back by that evidence. */
        private int span = 4;

        public Link(int span) {
            this.span = span;
        }

        /** Delegates, so it takes the link too and the two counts must agree. */
        public Link() {
            this(7);
        }

        public int span() {
            return span;
        }
    }

    /** The control: a static nested class takes no enclosing instance at all. */
    public static class Box {
        private final int size;

        public Box(int size) {
            this.size = size;
        }

        public int size() {
            return size;
        }
    }

    public String describe() {
        return label + new Link(1).span() + new Box(2).size();
    }
}
