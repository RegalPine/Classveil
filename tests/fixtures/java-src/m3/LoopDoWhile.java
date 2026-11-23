/** JRX-M3-005 do-while loop: unconditional first pass, back edge from the test. */
public final class LoopDoWhile {
    private LoopDoWhile() {}

    public static int countdown(int from) {
        int seen = 0;
        do {
            from--;
            seen++;
        } while (from > 0);
        return seen;
    }
}
