/**
 * Ground-truth fixture for a real static initializer block (JLS 8.7): a
 * statement that is not a field assignment has no declaration to fold onto, so
 * {@code <clinit>} stays a {@code static { }} block. Companion of
 * {@code TruthStaticInit}.
 * <p>
 * Compiled with {@code javac -g} (Java 8 target, no {@code -parameters}).
 */
public class TruthStaticBlock {
    private static int resets;

    public static int resets() {
        return resets;
    }

    private static void reset() {
        resets = 7;
    }

    static {
        reset();
    }
}
