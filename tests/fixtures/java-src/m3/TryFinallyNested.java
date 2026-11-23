/**
 * JRX-M3-003 nested try regions with finally on both levels: guard
 * ranges overlap only through nesting, handlers rethrow.
 */
public final class TryFinallyNested {
    private TryFinallyNested() {}

    public static int nested(int depth, int[] table) {
        int total = 0;
        try {
            try {
                total = table[depth];
                if (depth < 0) {
                    throw new IllegalArgumentException("depth");
                }
            } catch (ArrayIndexOutOfBoundsException inner) {
                total = -1;
            } finally {
                total += 100;
            }
        } finally {
            total += 1000;
        }
        return total;
    }
}
