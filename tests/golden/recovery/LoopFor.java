public final class LoopFor {
    private LoopFor() {
    }
    public static int squaresMod(int n, int mod) {
        int acc = 0;
        int i = 1;
        while (i <= n) {
            acc = (acc + i * i) % mod;
            ++i;
        }
        return acc;
    }
}
