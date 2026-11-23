/**
 * JRX-M3-005 recursion: self-recursive fib plus a mutually recursive
 * pair, exercising calls whose CFG has no loop back edges.
 */
public final class RecursiveFib {
    private RecursiveFib() {}

    public static long fib(int n) {
        if (n < 2) {
            return n;
        }
        return fib(n - 1) + fib(n - 2);
    }

    public static boolean isEven(int n) {
        return n == 0 || isOdd(n - 1);
    }

    public static boolean isOdd(int n) {
        return n != 0 && isEven(n - 1);
    }
}
