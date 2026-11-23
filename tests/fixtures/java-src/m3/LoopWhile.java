/** JRX-M3-005 while-shaped loop: test at the header, latch at the bottom. */
public final class LoopWhile {
    private LoopWhile() {}

    /** Back edge from the condition block to the header. */
    public static int sumBelow(int[] values, int limit) {
        int sum = 0;
        int i = 0;
        while (i < values.length && sum < limit) {
            sum += values[i];
            i++;
        }
        return sum;
    }
}
