import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicReference;

/**
 * Ground-truth fixture for type-level shapes (JRX-CORE-009 §declaration,
 * JRX-M4-002 §5).
 * <p>
 * Pinned defect families:
 * <ul>
 *   <li>a member type's binary name {@code TruthTypeShapes$State} must not be
 *       split as if the {@code $} were a package separator, and a class literal
 *       must render the source name {@code TruthTypeShapes.State.class}.</li>
 *   <li>an enum must render its constants, without the implicit {@code final},
 *       the implicit {@code extends Enum}, the synthetic {@code $VALUES} field
 *       or the {@code <clinit>} body.</li>
 *   <li>a declared generic type must survive erasure:
 *       {@code AtomicReference<State>}, not {@code AtomicReference}.</li>
 *   <li>a varargs parameter must render {@code String...}, not
 *       {@code String[]}.</li>
 *   <li>a widening cast the source had to write must survive, and one the
 *       surrounding expression supplies must not be repeated: {@code (double)
 *       failures / total} divides in {@code double}, {@code (long) count + rest}
 *       is plain {@code count + rest}.</li>
 * </ul>
 * No {@code switch} here on purpose: case-label recovery is out of scope for
 * this roadmap and would only add noise to the yardstick.
 */
public class TruthTypeShapes<T extends Comparable<T>> {
    /** Nested enum: constants only, no explicit constructor. */
    public enum State {
        CLOSED,
        OPEN,
        HALF_OPEN
    }

    /** Nested static holder class. */
    public static class Snapshot {
        private final State state;
        private final long takenAt;

        public Snapshot(State state, long takenAt) {
            this.state = state;
            this.takenAt = takenAt;
        }

        public State getState() {
            return state;
        }

        public long getTakenAt() {
            return takenAt;
        }
    }

    /** Generic field: the type argument must be preserved. */
    private final AtomicReference<State> state = new AtomicReference<State>(State.CLOSED);
    private final List<String> notes = new ArrayList<String>();

    public State current() {
        return state.get();
    }

    /** {@code getAndSet} hands back the previous value: same {@code V}. */
    public State swap(State next) {
        return state.getAndSet(next);
    }

    /** Class literal on a member type. */
    public static String kind() {
        return TruthTypeShapes.State.class.getName();
    }

    /** Varargs plus a generic method type parameter. */
    public static String join(String head, String... rest) {
        StringBuilder builder = new StringBuilder(head);
        for (String part : rest) {
            builder.append('/').append(part);
        }
        return builder.toString();
    }

    public static <V> V pickFirst(List<V> values, V fallback) {
        return values.isEmpty() ? fallback : values.get(0);
    }

    public boolean transition(State next) {
        if (next == null) {
            return false;
        }
        state.set(next);
        notes.add(next.name());
        return true;
    }

    /**
     * A widening no operand supplies. Dropping the cast prints {@code failures /
     * total}, which is a {@code long} division assigning zero to a double.
     */
    public static double rate(int failures, long total) {
        return (double) failures / total;
    }

    /** A widening the other operand supplies, so Java writes it implicitly. */
    public static long merged(int count, long rest) {
        return (long) count + rest;
    }

    /** A widening both operands owe the multiplication. */
    public static long spans(int from, int to) {
        return (long) from * to;
    }

    /** A widening the comparison consumes: `over` answers in `double`. */
    public static boolean over(int share, int whole) {
        return (double) share > (double) whole;
    }

    /** A widening only the shifted value carries: the distance stays an `int`. */
    public static long moved(int amount) {
        return (long) amount << 3;
    }
}
