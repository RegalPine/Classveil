/**
 * JRX-M3-003 exception shapes: single guarded region with one typed
 * handler plus a catch-all, exercising first-match exceptional edges.
 */
public final class TryCatchBasic {
    private TryCatchBasic() {}

    public static int parse(String text) {
        try {
            return Integer.parseInt(text);
        } catch (NumberFormatException expected) {
            return -1;
        }
    }

    /** finally block executed on both normal and exceptional exits. */
    public static int withFinally(boolean throwPath, int[] table) {
        int seen = 0;
        try {
            seen = table[0];
            if (throwPath) {
                throw new IllegalStateException("forced");
            }
            return seen;
        } catch (IllegalStateException expected) {
            return -seen;
        } finally {
            seen++;
        }
    }
}
