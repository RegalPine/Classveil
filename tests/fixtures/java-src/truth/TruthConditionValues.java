import java.util.List;

/**
 * Ground-truth fixture for condition-shaped values (JRX-CORE-009 §12,
 * JRX-M4-005 structured control flow).
 * <p>
 * Every method here compiles to a branch diamond whose merge produces the
 * {@code iconst_0}/{@code iconst_1} pair the Java source expresses as a boolean
 * or conditional <em>value</em> rather than as a branch. Recovering them as an
 * empty {@code if (...) { } else { }} plus an unrecovered return is the single
 * largest remaining placeholder source.
 * <p>
 * Compiled with {@code javac -g} (Java 8 target, StringBuilder-era semantics,
 * no {@code -parameters}).
 */
public class TruthConditionValues {
    /** Single comparison as a value: `ifnonnull` diamond over `iconst_0/1`. */
    public static boolean isNull(String text) {
        return text == null;
    }

    /** Non-null test folded into a boolean value. */
    public static boolean isPresent(String text) {
        return text != null;
    }

    /** Short-circuit `||` where the right arm is a call. */
    public static boolean isBlank(String text) {
        return text == null || text.isEmpty();
    }

    /** Short-circuit `&&` with a negated call: the two-level diamond chain. */
    public static boolean isCanary(String versionId, String stableVersionId) {
        return versionId != null && !versionId.equals(stableVersionId);
    }

    /** Plain boolean operands joined by `&&` (no comparison involved). */
    public static boolean bothAllowed(boolean primary, boolean secondary) {
        return primary && secondary;
    }

    /** Comparison combined with a flag by `||`. */
    public static boolean shouldFlush(List<String> pending, int limit) {
        return pending.isEmpty() || pending.size() >= limit;
    }

    /** Ternary whose taken arm has a side effect (arm-purity premise). */
    public static int scale(boolean hot, int base) {
        return hot ? base * 2 : fallback(base);
    }

    /** Simplest ternary over two pure operands. */
    public static String firstChoice(String primary, String backup) {
        return primary != null ? primary : backup;
    }

    /** Ternary nested in a comparison-as-value context. */
    public static long deadline(boolean fresh, long now, long ttl) {
        return fresh ? now + ttl : now;
    }

    static int fallback(int base) {
        return base > 0 ? -base : 0;
    }
}
