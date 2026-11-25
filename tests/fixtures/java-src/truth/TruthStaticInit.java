/**
 * Ground-truth fixture for static initialization (JLS 8.7, JVMS 2.9.2).
 * <p>
 * javac collects every static field initializer into {@code <clinit>}. A
 * {@code static void <clinit>()} is not a name any source can contain, and a
 * {@code static { log = ...; }} block is Java but not what was written: the
 * assignment belongs on the declaration. The nested class keeps a real static
 * block, whose statements have a life of their own and must stay a block
 * ({@code TruthStaticBlock}).
 * <p>
 * Compiled with {@code javac -g} (Java 8 target, no {@code -parameters}).
 */
public class TruthStaticInit {
    /** A {@code ConstantValue} constant never reaches {@code <clinit>}. */
    private static final int LIMIT = 16;
    /** Both initializers are plain assignments the fold moves back onto the fields. */
    private static final String prefix = System.getProperty("cv.key") + ":";
    private static int created = LIMIT;

    public static String key(String name) {
        created = created + 1;
        return prefix + name + created;
    }

}
