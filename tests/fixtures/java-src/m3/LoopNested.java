/** JRX-M3-005 nested loops sharing an exit test (nesting forest shape). */
public final class LoopNested {
    private LoopNested() {}

    public static int pairCount(int limit, int cap) {
        int total = 0;
        for (int i = 0; i < limit; i++) {
            for (int j = i; j < limit; j++) {
                if (i * j > cap) {
                    break;
                }
                total++;
            }
        }
        return total;
    }
}
