import java.util.Arrays;
import java.util.List;

/**
 * Ground-truth fixture for calls that pass an array.
 * <p>
 * The arity check a body is held to counts what a descriptor declares, and a
 * method forwarding a varargs parameter to another method takes exactly one
 * operand: the array itself. Character-scanning the descriptor instead of
 * parsing it counts the array's leading `[` as a parameter of its own, so
 * `Arrays.asList(values)` looks short by one, the method fails its own internal
 * consistency check, and the whole recovered body is thrown away - which renders
 * as `public static List asList(String values);` and reaches javac only as
 * `missing method body, or declare abstract`.
 * <p>
 * Compiled with {@code javac -g} (Java 8 target, no {@code -parameters}), like
 * every other fixture under this directory.
 */
public class TruthArrayArgs {
    /** One array operand against the descriptor `([Ljava/lang/Object;)`. */
    public static List<String> asList(String... values) {
        return Arrays.asList(values);
    }

    /** The array is built inline from three trailing arguments. */
    public static String path(String tenant, String group, String dataId) {
        return String.join("/", tenant, group, dataId);
    }

    /** Two dimensions are still one parameter. */
    public static int rank(int[][] grid) {
        return rows(grid);
    }

    private static int rows(int[][] cells) {
        return cells.length;
    }
}
