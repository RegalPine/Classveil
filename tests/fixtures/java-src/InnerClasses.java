public class InnerClasses {
    public static class StaticNested { public int v() { return 1; } }
    public class Inner { public int v() { return 2; } }
    public Runnable anonymous() {
        return new Runnable() { @Override public void run() { } };
    }
    public Runnable local() {
        class Local implements Runnable { @Override public void run() { } }
        return new Local();
    }
}
