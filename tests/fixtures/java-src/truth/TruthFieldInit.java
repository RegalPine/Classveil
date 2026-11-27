import java.util.HashMap;
import java.util.Map;

/**
 * Ground-truth fixture for instance field initializers (JLS 8.7, JVMS 2.9.2,
 * JRX-M4-011 §6.5).
 * <p>
 * javac copies every instance variable initializer into each constructor that
 * does not delegate to another one, ahead of that constructor's own statements.
 * The recovered body therefore states {@code this.tags = new HashMap();} where
 * the source wrote the assignment on the declaration, and the declaration
 * arrives bare.
 * <p>
 * The copy is not separable from a statement the author spelled by its shape -
 * {@code TruthCallSite} states that very shape as its constructor's body. What
 * separates them is the {@code LineNumberTable}: javac attributes a copied store
 * to the line of the declaration, which precedes the constructor's first
 * statement, while a store written in the body carries its own line, at or
 * after it. {@link #TruthFieldInit(boolean)} states the twin, and so does the
 * other constructor - {@code quiet} is written in both bodies, with a different
 * value in each, which no single declaration can hold.
 * <p>
 * Compiled with {@code javac -g} (Java 8 target, no {@code -parameters}).
 */
public class TruthFieldInit {
    /** Copied into the constructor; the fold moves it back onto the declaration. */
    private final Map<String, String> tags = new HashMap<>();
    /** Copied too, and written again below - the lines tell the two apart. */
    private int retries = 3;

    private final String name;

    /** Declared bare, so the assignment opening each constructor is the author's. */
    private boolean quiet;

    public TruthFieldInit(String name) {
        this.quiet = false;
        this.name = name;
        this.retries = 9;
    }

    /**
     * The counter-example: {@code this.quiet = true} is the copy's twin in shape
     * and in position, the first statement after the delegation to {@code Object},
     * and the only thing telling it apart is the line the store is attributed to.
     */
    public TruthFieldInit(boolean quiet) {
        this.quiet = true;
        this.name = quiet ? "quiet" : "loud";
    }

    /** The delegation carries no copy, so nothing here is folded either. */
    public TruthFieldInit() {
        this("anon");
    }

    public String describe() {
        return name + tags.size() + retries + quiet;
    }
}
