public class Arrays {
    public int[][] matrix(int n) {
        int[][] m = new int[n][n + 1];
        for (int i = 0; i < n; i++) { for (int j = 0; j <= n; j++) { m[i][j] = i * j; } }
        return m;
    }
    public int[][][] cube() { return new int[2][3][4]; }
    public String[] names() { return new String[] { "a", "b" }; }
    public int sum(int[] values) { int s = 0; for (int v : values) s += v; return s; }
}
