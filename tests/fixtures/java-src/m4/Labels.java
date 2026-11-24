/*
 * M7-WF-01 recovery fixture: labeled statements and labeled transfers.
 *
 * Exercises the generator paths for `Labeled`, `Break { label }` and
 * `Continue { label }`, which no earlier corpus class reached (JRX-M4-005 §8,
 * JRX-TECH-017 §18.2 Java language-structure dimension). Java 8 only.
 */
public class Labels {

    /** Nested loops broken out of by an outer label. */
    public int search(int[][] matrix, int target) {
        outer:
        for (int row = 0; row < matrix.length; row++) {
            for (int column = 0; column < matrix[row].length; column++) {
                if (matrix[row][column] == target) {
                    break outer;
                }
            }
        }
        return -1;
    }

    /** Skips an inner dimension without leaving the outer loop. */
    public int skip(int[][] matrix, int forbidden) {
        int total = 0;
        rows:
        for (int[] row : matrix) {
            if (row.length == 0) {
                continue rows;
            }
            for (int value : row) {
                if (value == forbidden) {
                    continue rows;
                }
                total += value;
            }
        }
        return total;
    }

    /** A labeled block plus a standalone empty statement. */
    public int block(int value) {
        int result = value;
        tagged:
        {
            result = result + 1;
            ;
        }
        return result;
    }
}
