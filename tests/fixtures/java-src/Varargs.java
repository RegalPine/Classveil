public class Varargs {
    public int sum(int... values) { int s = 0; for (int v : values) s += v; return s; }
    public String join(String sep, String... parts) { return String.join(sep, parts); }
}
