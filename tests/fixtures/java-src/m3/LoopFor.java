/** JRX-M3-005 counted for loop with an induction variable. */
public final class LoopFor {
    private LoopFor() {}

    public static int squaresMod(int n, int mod) {
        int acc = 0;
        for (int i = 1; i <= n; i++) {
            acc = (acc + i * i) % mod;
        }
        return acc;
    }
}
