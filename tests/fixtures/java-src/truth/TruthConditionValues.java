import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.atomic.AtomicInteger;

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
    /** A cache the source consults once per call, so a fold may not repeat it. */
    static Map<String, String> LOOKUP = new HashMap<>();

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

    /**
     * `&&` in <em>condition</em> position: the guard clause a real service
     * writes. The merge is a normal block, not an `iconst_0`/`iconst_1` pair, so
     * the value-side chain premise cannot see it - the two tests have to be
     * joined while the structure is built.
     */
    public static String keyed(String tenant, String dataId) {
        if (tenant != null && !tenant.isEmpty()) {
            return tenant + "/" + dataId;
        }
        return dataId;
    }

    /** `||` in condition position: the second test only runs when the first fails. */
    public static boolean skip(String text, int length) {
        if (text == null || length <= 0) {
            return true;
        }
        return false;
    }

    /**
     * A header whose jump takes the <em>true</em> reading (`ifne`), which is what
     * `if (!closed)` compiles to. The fall-through is the `then` arm, so the
     * header has to carry the `!`; dropping it states the opposite method body.
     */
    public static int drain(boolean closed, int pending) {
        if (!closed) {
            return 0;
        }
        return pending;
    }

    /**
     * A chain whose head block already computed something: the tests join into
     * one header, and the statements before them stay where they are. Only the
     * absorbed test blocks may carry nothing.
     */
    public static String keyOf(String tenant, String tag) {
        int width = tenant.length() + tag.length();
        if (tag != null && !tag.isEmpty()) {
            return tenant + "/" + tag + width;
        }
        return tenant;
    }

    /**
     * A chain that must <em>not</em> fold: the second test's block also runs
     * {@code list.remove(item)}, whose result nothing reads. Nothing else looks at
     * that value, so a premise that only asks "is this value read?" accepts the
     * block and the absorbed statement vanishes - a condition that compiles and
     * does something else. The shape has to stay two nested {@code if}s.
     */
    public static boolean drop(List<String> list, String item) {
        if (list != null) {
            list.remove(item);
            if (list.isEmpty()) {
                return true;
            }
        }
        return false;
    }

    /**
     * A test on the value the source <em>named</em>: the call is stored, the
     * branch reads the local back. The SSA pass rewrites that read into the call
     * it stands for, so the branch operand no longer mentions the local at all,
     * and a guard built from it either prints the call a second time - source
     * that compiles and takes a permit twice - or cannot see the test and leaves
     * the diamond unfolded.
     */
    public static boolean acquired(AtomicInteger permits) {
        int left = permits.decrementAndGet();
        return left >= 0;
    }

    /**
     * Two named tests joined by {@code &&}. Only the first read sits beside the
     * test that uses it; the second block holds nothing but its own load, so a
     * fold that reads the operands back has to look past its own block.
     */
    public static boolean bothAcquired(AtomicInteger first, AtomicInteger second) {
        int left = first.decrementAndGet();
        int right = second.decrementAndGet();
        return left >= 0 && right >= 0;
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

    /** Comparison the branch carries only as a three-way result (§8.3). */
    public static int overRate(double rate, double limit) {
        return rate > limit ? 2 : 1;
    }

    /** The opposite polarity, which javac spells with the other variant. */
    public static int underRate(double rate, double limit) {
        return rate < limit ? 2 : 1;
    }

    /** A long ordering, which needs no NaN to decide its reading. */
    public static boolean expired(long now, long created, long timeout) {
        return now - created > timeout;
    }

    /**
     * The same test, but <em>stored</em> instead of returned. javac branches on
     * it and materialises {@code iconst_1}/{@code iconst_0} on the two edges, so
     * the merge of the pair lands in a {@code boolean} local. The merge is the
     * JVM's spelling of the test, not a choice the author made: reading it back
     * as {@code a > b} is the source, while a ternary here prints
     * {@code a <= b ? 0 : 1} - an int where Java has a {@code boolean}.
     */
    public static boolean evict(long now, long created, long timeout) {
        boolean stale = now - created > timeout;
        if (stale) {
            record(new String[0]);
        }
        return stale;
    }

    /**
     * The same {@code iconst_0}/{@code iconst_1} merge received by an {@code int}
     * local: here the author <em>did</em> write a ternary, and the declared type
     * is the only thing that tells the two apart. Collapsing this one to the test
     * would hand a {@code boolean} to an {@code int}.
     */
    public static int mark(List<String> items) {
        int flag = items.isEmpty() ? 0 : 1;
        return flag + 2;
    }

    /** A {@code ? 1 : 0} handed straight to a call, with no local to name it. */
    public static int penalty(boolean hot) {
        record(new String[hot ? 1 : 0]);
        return 0;
    }

    /**
     * Two three-way comparisons in <em>statement</em> position: nothing merges an
     * {@code iconst_0}/{@code iconst_1} pair here, so no ternary fold exists to
     * spell them. The comparison result is published as nothing on purpose - the
     * minted {@code if} header is what gives it an operator - and a premise that
     * asks whether the branch operand recovered rejects the very shape the header
     * is for, leaving {@code if (/* unknown expression *)}.
     */
    public static boolean trip(long total, long minimum, double rate, double threshold) {
        if (total >= minimum) {
            if (rate > threshold) {
                return true;
            }
        }
        return false;
    }

    static int fallback(int base) {
        return base > 0 ? -base : 0;
    }

    /**
     * A ternary whose guard reads through a named local. The call is stored and
     * then used twice - once as an argument, once as the array the test takes the
     * length of - so copy-propagation leaves the branch operand standing on the
     * call itself. A fold that moves the call would run it a second time; a fold
     * that reads the local spells what the author wrote.
     */
    public static int family(String csv) {
        String[] parts = split(csv);
        record(parts);
        return parts.length == 16 ? 6 : 4;
    }

    /**
     * A short-circuit chain whose two operands both read one named local. The call
     * is stored, the local is tested against null and then read again inside the
     * same condition, so the stored value has more than one reader and the chain
     * may only fold when the fold is known to print the name instead of repeating
     * the call.
     */
    public static boolean decoded(String csv) {
        String[] parts = split(csv);
        return parts != null && parts.length > 1;
    }

    /**
     * The same chain inside a {@code try}. The guarded region puts an exception
     * edge between the branch and the join the merged boolean is read at, so the
     * sink the chain search looks for is a block the region owns rather than the
     * one the two tests fall through to.
     */
    public static boolean guarded(String csv) {
        try {
            String[] result = split(csv);
            return result != null && result.length > 1;
        } catch (Exception e) {
            return false;
        }
    }

    static String[] split(String csv) {
        return csv.split(",");
    }

    /**
     * A ternary whose arm is the value a named local holds. The call is stored,
     * the test reads the local and so does the arm, so copy-propagation leaves the
     * merge carrying the definition the store wrote instead of the read the arm
     * block made. Spelled from the definition the fold repeats the cache lookup -
     * source that compiles and asks the map twice - while spelled from the read it
     * is the name the author wrote.
     */
    public static String cachedOrSnapshot(String key) {
        String cached = LOOKUP.get(key);
        return cached != null ? cached : load(key);
    }

    /** The same arm one level down, where the diamond sits inside a branch. */
    public static String cachedInside(String key, boolean missing) {
        String cached = LOOKUP.get(key);
        if (missing) {
            return cached != null ? cached : load(key);
        }
        return cached;
    }

    static String load(String key) {
        return LOOKUP.get("fallback:" + key);
    }

    /**
     * A raw receiver states no type argument, so the erased {@code Object}
     * the call hands back only becomes a {@code String} through the cast:
     * it is the source's own text here and has to survive recovery.
     */
    @SuppressWarnings("rawtypes")
    public static String fromRaw(Map raw, String key) {
        return (String) raw.get(key);
    }

    static void record(String[] parts) {
    }
}
