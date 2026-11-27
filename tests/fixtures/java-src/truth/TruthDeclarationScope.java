import java.io.ByteArrayOutputStream;
import java.util.ArrayList;
import java.util.Iterator;
import java.util.List;
import java.util.Map;

/**
 * Ground-truth fixture for where a local declaration belongs (JRX-M4-004 §9.3,
 * §9.5, JRX-M4-007 §7).
 * <p>
 * Two shapes make the statement stage give up a declaration it should have
 * written. Both come from reading the slot instead of the value.
 *
 * <ul>
 *   <li>A named local whose initializer is a condition-shaped value: the store
 *       opens a {@code LocalVariableTable} range, and the value it stores is an
 *       SSA merge, which §9.5 forbids spelling - although the expression stage
 *       had already turned that merge into a {@code ?:} the source really wrote.
 *       The result was a bare {@code value = ready ? 1 : 2;} assignment to a
 *       name no statement ever declared.</li>
 *   <li>A local whose slot javac hands to another variable when its scope ends:
 *       the later lifetime is read in a block the first write does not dominate,
 *       so §9.3 concluded the declaration belonged in a wider scope and published
 *       none. Asked of the <em>value</em> the write defines, every access sits
 *       inside the block that wrote it.</li>
 * </ul>
 * <p>
 * Two other shapes this fixture renders are known gaps that belong to different
 * rules and are deliberately left unasserted: the {@code encoded.length == 0}
 * test comes back as {@code if (encoded.length)} (a comparison whose operands
 * reach the generator as a bare int), and the {@code new Object[] { ... }}
 * initializer reaches the source as element stores that run ahead of the
 * declaration it should have been written with.
 * <p>
 * Compiled with {@code javac -g} and without {@code -parameters}, like every
 * other truth fixture.
 */
public class TruthDeclarationScope {
    /**
     * An array field, so the enhanced {@code for} below reads its temporaries
     * from a descriptor the class file states exactly: a verification type
     * collapses {@code byte[]} into {@code int[]} (JVMS 2.3.6), and a temporary
     * fed from a local read would therefore be declared with the wrong type.
     */
    private byte[][] tables;

    /**
     * A named local opened by a merge store. The declaration is what the author
     * wrote, and the read below it must name the variable rather than repeat the
     * branch.
     */
    public static int ternaryLocal(boolean ready) {
        int value = ready ? 1 : 2;
        return value * 3;
    }

    /**
     * The same shape on a reference type, where the two arms are an allocation
     * and a call: repeating the initializer at each read would run both.
     */
    public static byte[] ternaryArrayLocal(String content) {
        byte[] encoded = content == null ? new byte[0] : content.getBytes();
        if (encoded.length == 0) {
            return new byte[] {0};
        }
        return encoded;
    }

    /**
     * A slot that outlives its first variable. The enhanced {@code for} binds an
     * anonymous iterator in a slot javac reuses for {@code replay} once the loop
     * ends, and {@code replay} is read in a block the iterator's store does not
     * dominate. The iterator is still declared where it is written; {@code replay}
     * is declared too, only after the stores that fill it (see the class note).
     */
    public static int copyEntries(Map<String, String> metadata) {
        int copied = 0;
        if (metadata != null) {
            for (Map.Entry<String, String> entry : metadata.entrySet()) {
                copied += entry.getKey().length();
            }
        }
        Object[] replay = new Object[] {metadata, copied};
        return copied + replay.length;
    }

    /**
     * A boolean local fed by a short-circuit chain: the merge is the value of
     * {@code &&}, which the expression stage recovers as an operator, so the
     * store is again the declaration the source wrote.
     */
    public static boolean chainLocal(String text) {
        boolean present = text != null && !text.isEmpty();
        return present;
    }

    /**
     * One slot, two loops' temporaries. Each enhanced {@code for} over an array
     * keeps the array, its length and its counter in slots the
     * {@code LocalVariableTable} never names, and declaring a local between the
     * two loops moves the second one's temporaries up by a slot: the slot that
     * held the first loop's {@code int} length goes on to hold the array. Read
     * as one variable, that store is {@code local2 = tables} on an {@code int}
     * local - source javac rejects. Read as lifetimes, the second loop declares
     * its own temporary and every read inside it names that one.
     */
    public int assemble() {
        for (byte[] row : tables) {
            if (row == null) {
                return -1;
            }
        }
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        for (byte[] row : tables) {
            out.write(row, 0, row.length);
        }
        return out.size();
    }

    /**
     * The same pair of loops fed from a <em>parameter</em> instead of a field, so
     * the type of the temporaries can only come out of the debug row: what the
     * verifier reports for a {@code byte[][]} local is {@code int[][]} (JVMS
     * 2.3.6), and reading the temporary's type off the operand stack therefore
     * declares it {@code int[][] local1 = chunks;} - source javac rejects. The
     * {@code LocalVariableTable} row of {@code chunks} says {@code [[B}, and that
     * is the evidence the declaration has to use (JRX-M4-007 §6.2).
     */
    public static int assembleInto(byte[][] chunks) {
        for (byte[] row : chunks) {
            if (row == null) {
                return -1;
            }
        }
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        for (byte[] row : chunks) {
            out.write(row, 0, row.length);
        }
        return out.size();
    }

    /**
     * A local the source writes twice. Only the first store opens a declaration,
     * so the value the second one puts in the slot carries no name of its own;
     * rendering it wherever it is read runs the allocation again per read and
     * hands {@link #drain} a buffer that is not the one the method measures.
     */
    public static int rewritten(boolean stale) {
        ByteArrayOutputStream buffer = new ByteArrayOutputStream();
        buffer.write(42);
        if (stale) {
            buffer = new ByteArrayOutputStream();
            drain(buffer, buffer.size());
        }
        return buffer.size();
    }

    /** Reads its argument twice, so a repeated allocation shows up twice. */
    private static int drain(ByteArrayOutputStream from, int size) {
        return from.size() + size;
    }

    /**
     * Two enhanced {@code for}s in a row over lists. The first iterator is dead
     * when its loop ends, so javac hands the same slot to the second one and the
     * {@code LocalVariableTable} covers both lifetimes with one name: the second
     * loop opens on a plain {@code it = second.iterator();} store rather than on a
     * declaration. Both loops still read as the {@code for} the source wrote.
     */
    public static int twice(List<String> first, List<String> second) {
        int total = 0;
        for (String value : first) {
            total += value.length();
        }
        for (String other : second) {
            total += other.length();
        }
        return total;
    }

    /**
     * A local whose type arguments only the {@code LocalVariableTypeTable}
     * states: the {@code LocalVariableTable} descriptor of {@code copy} is the
     * erased {@code Ljava/util/List;}, so reading it alone declares a raw
     * {@code List} and every {@code get} off it hands back {@code Object}.
     */
    public static String firstOrEmpty(List<String> values) {
        List<String> copy = new ArrayList<String>(values);
        if (copy.isEmpty()) {
            return "";
        }
        return copy.get(0);
    }

    /**
     * A raw {@code Iterator} states no element type, so the erased
     * {@code Object} that {@code next()} hands back only becomes a
     * {@code String} through the cast: it is the source's own text here
     * and has to survive recovery.
     */
    @SuppressWarnings("rawtypes")
    public static String rawFirst(Iterator it) {
        return (String) it.next();
    }

    /**
     * Two enhanced {@code for}s whose element types differ share the iterator
     * slot: one declaration cannot answer to both lifetimes, so the recovered
     * iterator stays raw and both element casts are the source's own text.
     */
    public static int mixed(List<String> names, List<Integer> codes) {
        int total = 0;
        for (String name : names) {
            total += name.length();
        }
        for (Integer code : codes) {
            total += code;
        }
        return total;
    }

    /**
     * The shape the compiler writes, spelled out by the author instead. The
     * bytecode is identical to {@link #twice}'s first loop, but {@code it} is a
     * name the {@code LocalVariableTable} states, so it is source text: folding
     * it back into an enhanced {@code for} would report a loop nobody wrote.
     */
    public static int spelledLoop(List<String> values) {
        int total = 0;
        Iterator<String> it = values.iterator();
        while (it.hasNext()) {
            String value = it.next();
            total += value.length();
        }
        return total;
    }
}
