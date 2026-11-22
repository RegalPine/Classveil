public class NativeSync {
    private final Object lock = new Object();
    public native int nativeCall(int v);
    public synchronized void syncMethod() { }
    public void syncBlock() { synchronized (lock) { System.out.println("in"); } }
    public strictfp double strict(double a, double b) { return a / b; }
}
