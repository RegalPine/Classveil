import java.util.ArrayList;
import java.util.List;

/**
 * Ground-truth fixture for naming fidelity (JRX-CORE-009 §variable recovery).
 * <p>
 * Pinned defect families:
 * <ul>
 *   <li>self-assignment: a constructor/method parameter whose name equals a
 *       field name. When the declaration renders as {@code arg0} while the body
 *       renders the real name, {@code this.tenant = tenant} silently assigns the
 *       field to itself and still compiles - the worst possible outcome.</li>
 *   <li>lost declaration: {@code String key = ...} rendered as a bare
 *       assignment {@code key = ...}, which does not compile.</li>
 * </ul>
 * Compiled with {@code javac -g} and deliberately WITHOUT {@code -parameters},
 * so the only name evidence is the LocalVariableTable.
 */
public class TruthNaming {
    private final String tenant;
    private final int limit;
    private final long[] weights;

    public TruthNaming(String tenant, int limit, long[] weights) {
        this.tenant = tenant;
        this.limit = limit;
        this.weights = weights;
    }

    /** Every local here is declared once and then read; each needs a type. */
    public String describe(String separator) {
        String key = tenant + separator + limit;
        List<String> parts = new ArrayList<String>();
        parts.add(key);
        int total = 0;
        for (int index = 0; index < weights.length; index++) {
            total += (int) weights[index];
        }
        String summary = key + ":" + total;
        return summary;
    }

    /** A parameter named exactly like a field, in a non-constructor method. */
    public boolean matches(String tenant) {
        return this.tenant.equals(tenant);
    }

    /**
     * A boolean value whose guard reads a field. Ternary and diamond folding
     * reject a guard that is not provably effect-free, and a field read was
     * classified as an effect until §7.5's "shared, never duplicated" intent was
     * separated from purity, so this shape used to lose its return value.
     */
    public boolean isUnnamed() {
        return tenant == null;
    }

    /** Same shape through a static field, the getstatic half of the rule. */
    public boolean isLimited() {
        return limit > 0;
    }
}
