/**
 * Ground-truth fixture for array element access.
 * <p>
 * Loading an element of a `long`, `float`, `double` or reference array currently
 * destroys the whole enclosing method body: the statement stage publishes an
 * `unknown statement` and records no diagnostic explaining why. Loading from an
 * `int`, `byte` or `char` array works, and storing into a `long` array works, so
 * the boundary is the load of a non-`int`-shaped element rather than category-2
 * slots in general.
 * <p>
 * Each method here is one basic block, which keeps the reproduction minimal: a
 * single `*aload` followed by the matching return.
 */
public class TruthArrays {
    private final long[] counters;
    private final String[] names;

    public TruthArrays(long[] counters, String[] names) {
        this.counters = counters;
        this.names = names;
    }

    public static long loadLong(long[] values) {
        return values[0];
    }

    public static float loadFloat(float[] values) {
        return values[0];
    }

    public static double loadDouble(double[] values) {
        return values[0];
    }

    public static Object loadReference(Object[] values) {
        return values[0];
    }

    /** The control: an `int` element loads correctly today. */
    public static int loadInt(int[] values) {
        return values[0];
    }

    /** The control: storing a `long` element works today. */
    public static void storeLong(long[] values, long update) {
        values[0] = update;
    }

    /** A field-held array, the shape that appears in real holders. */
    public long total() {
        return this.counters[0] + this.counters[1];
    }

    public String first() {
        return this.names[0];
    }

    /**
     * `new byte[rows][]` allocates a `byte[][]` whose elements are still
     * unallocated arrays. javac spells it `anewarray "[B"`, so the created type
     * carries two dimensions while only the first one is sized, and the source
     * has to put the empty bracket after the size expression (JLS 15.10).
     */
    public static byte[][] ragged(int rows) {
        byte[][] table = new byte[rows][];
        return table;
    }

    /** Both dimensions sized: `multianewarray "[[I"` with 2. */
    public static int[][] matrix(int rows, int columns) {
        return new int[rows][columns];
    }

    /** The initializer form keeps every bracket in front of the braces. */
    public static int[] filled() {
        return new int[] { 1, 2 };
    }
}
