/**
 * Ground-truth fixture for the access bridges javac writes for private members
 * (JLS 6.6.1, 8.5.1, 8.1.3, JRX-M4-011 §6.5).
 * <p>
 * A private member stays private to the class that declares it, so a use of it
 * from a *different* class - and each nested class compiles to its own class -
 * cannot be encoded as a direct {@code getfield}. javac therefore adds a static
 * {@code access$NNN} method to the owner, one per shape, and rewrites every such
 * use into a call to it. The bridge carries {@code ACC_SYNTHETIC}, and §5.4 never
 * prints a synthetic member: left alone, the output names a method it does not
 * declare, which is code javac rejects. The same rule removes the receiver,
 * because the instance a bridge takes is the {@code this$0} link, and JLS 8.5.1
 * says the source spelled no name for that instance at all.
 * <p>
 * {@link Inner} walks the six shapes: read an instance field, write one, read a
 * static field, write one, call an instance method, call a static one. Writing
 * and calling have to come back as the author's own statement rather than as a
 * value, and a *static* member keeps its owner's qualifier - bare {@code stat}
 * does not resolve from here (JLS 8.5.2), so {@code TruthBridge.stat} is the
 * spelling that both compiles and matches the source's meaning.
 * <p>
 * {@link #readPkg()} is the shape no bridge explains: {@code pkg} is
 * package-private, so the compiler needed no helper and emits
 * {@code this$0.pkg} straight. Only the link has to go. {@link #privOf} and
 * {@link #shoutOf} are the second control - there the receiver is a parameter
 * the author *did* name, so the qualifier must survive its link.
 * <p>
 * {@link #readSecret} is the third control. A private member of another instance
 * of the *same* class is directly reachable (JLS 6.6.1), so no bridge exists and
 * nothing here may be rewritten. {@link #viaLambda} is the fourth: the body is
 * desugared into a synthetic method of {@code TruthBridge} itself, which keeps
 * every access inside the declaring class.
 * <p>
 * The fifth control is the namespaces. {@code Inner} declares a method spelled
 * {@code priv} and both a field and a local spelled {@code shout}. A variable name
 * and a method name never compete (JLS 6.5.6.1), so reading the enclosing
 * {@code priv} still means the enclosing field and calling {@code shout} still
 * means the enclosing method; dropping the link is right in both. Guarding the
 * drop on the other namespace instead would leave the two bridges standing.
 * <p>
 * Compiled with {@code javac -g} (Java 8 target, no {@code -parameters}).
 */
public class TruthBridge {
    private static int stat;
    private String priv;
    /** Package-private: reachable without a bridge, yet still via {@code this$0}. */
    String pkg;

    private String shout(String tail) {
        return priv + tail + stat;
    }

    private static int twice(int n) {
        return n * 2;
    }

    public class Inner {
        /** Private to {@code Inner} and read inside it, which needs no bridge. */
        private int secret;
        /**
         * A method of the same spelling as the enclosing field. Variables and methods are
         * separate namespaces (JLS 6.5.6.1), so {@link #readPriv()} still reads the outer
         * field and the bridge still has to be inlined.
         */
        public String priv() {
            return "inner";
        }
        /** The crossing control: a variable does not obscure a method either. */
        private int shout;

        public String readPriv() {
            return priv;
        }

        public void writePriv(String value) {
            priv = value;
        }

        public int readStat() {
            return stat;
        }

        public void writeStat(int value) {
            stat = value;
        }

        public String callPriv(String tail) {
            return shout(tail);
        }

        /** A local named {@code shout} leaves the call in the method namespace. */
        public String callPrivUnderLocal(String tail) {
            int shout = this.shout;
            return shout(tail + shout);
        }

        public int callStatic(int n) {
            return twice(n);
        }

        public String readPkg() {
            return pkg;
        }

        public int readSecret(Inner other) {
            return other.secret + secret;
        }

        /** The receiver is the author's own parameter, so it stays spelled out. */
        public String privOf(TruthBridge other) {
            return other.priv;
        }

        /** A sister nested class: the bridge sits in {@code TruthBridge$Sister}. */
        public String statOfSister() {
            return Sister.marked;
        }

        public String shoutOf(TruthBridge other, String tail) {
            return other.shout(tail);
        }
    }

    public static class Sister {
        private static String marked = "m";

        public static String marked() {
            return Sister.marked;
        }
    }

    /** Uses from the outer side, so the calls go through {@link Inner}'s own members. */
    public String useInner() {
        Inner inner = new Inner();
        inner.writePriv("x");
        return inner.readPriv() + inner.readPkg() + inner.callPriv("!") + inner.readSecret(inner);
    }

    public String viaLambda(int n) {
        Runnable r = () -> System.out.println(priv + stat + shout("l") + twice(n));
        r.run();
        return "";
    }
}
