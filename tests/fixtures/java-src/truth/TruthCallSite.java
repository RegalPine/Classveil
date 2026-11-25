/**
 * Ground-truth fixture for call-site and constant spelling
 * (JRX-CORE-009 §8.8, JRX-M4-009 source generation).
 * <p>
 * Pinned defect families:
 * <ul>
 *   <li>a static call on another class must keep its owner qualifier:
 *       {@code System.currentTimeMillis()}, never {@code currentTimeMillis()};
 *       the unqualified form does not compile.</li>
 *   <li>a static call on the same class must stay unqualified.</li>
 *   <li>a {@code char} fed to {@code StringBuilder.append(char)} arrives in the
 *       bytecode as {@code bipush 39} - an {@code int} constant whose character
 *       type comes from the descriptor. It must render as {@code '\''}, not as
 *       {@code 39}.</li>
 * </ul>
 * Compiled with {@code javac -g}, no {@code -parameters}.
 */
public class TruthCallSite {
    private final long createdAt;

    public TruthCallSite() {
        this.createdAt = System.currentTimeMillis();
    }

    /** Cross-class static call: the owner must be rendered. */
    public static long now() {
        return System.currentTimeMillis();
    }

    /** Cross-class static call with an argument. */
    public static int parse(String text) {
        return Integer.parseInt(text);
    }

    /** Two-argument java.lang.Math call. */
    public static int clamped(int value) {
        return Math.max(value, 0);
    }

    /** Inherited static call through the own class name. */
    public static String describe(int value) {
        return String.valueOf(value);
    }

    /** Same-class static call: must NOT gain a qualifier. */
    public static int twice(int value) {
        return clamped(value) * 2;
    }

    /** Instance dispatch on `this` stays unqualified too. */
    public int matched(int value) {
        return clamped(value) + parseLocal(value);
    }

    private int parseLocal(int value) {
        return value & 0xFF;
    }

    /** Char literals fed to append(char) inside a StringBuilder chain. */
    public static String quote(String name) {
        StringBuilder builder = new StringBuilder();
        builder.append('[');
        builder.append('\'');
        builder.append(name);
        builder.append('\'');
        builder.append(']');
        return builder.toString();
    }

    /** The same chars through string concatenation instead of a builder. */
    @Override
    public String toString() {
        return "TruthCallSite{createdAt=" + createdAt + '}';
    }
}
