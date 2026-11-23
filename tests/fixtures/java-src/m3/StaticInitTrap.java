/**
 * JRX-M3-012 static-initializer trap: <clinit> with branches, a guarded
 * region around Class.forName and an ExceptionInInitializerError path,
 * so the analysis pipeline must handle synthetic-style initialization.
 */
public final class StaticInitTrap {
    /** Branchy initializer with a try/catch inside <clinit>. */
    static final Class<?> LOADED;
    static final int MARK;

    static {
        Class<?> loaded;
        try {
            loaded = Class.forName("java.lang.String");
        } catch (ClassNotFoundException missing) {
            loaded = null;
        }
        LOADED = loaded;
        MARK = loaded == null ? -1 : 1;
    }

    public static Class<?> loaded() {
        return LOADED;
    }

    public static int mark() {
        return MARK;
    }
}
