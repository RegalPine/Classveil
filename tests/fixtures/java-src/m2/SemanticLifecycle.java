/**
 * M2 semantic fixture: object lifecycle, arrays, type checks,
 * exception handling and synchronization.
 */
public class SemanticLifecycle {
    private final Object lock = new Object();

    String make() {
        StringBuilder builder = new StringBuilder();
        builder.append("x");
        Object raw = builder.toString();
        String text = (String) raw;
        if (text instanceof String) {
            return text;
        }
        return "";
    }

    int arrays(int n) {
        int[] ints = new int[n];
        ints[0] = 7;
        String[] names = new String[n];
        names[0] = "a";
        int[][] matrix = new int[n][n];
        matrix[0][0] = ints[0];
        return matrix[0][0] + names.length;
    }

    void guarded() throws Exception {
        synchronized (lock) {
            try {
                throw new Exception("boom");
            } catch (Exception e) {
                throw e;
            }
        }
    }
}