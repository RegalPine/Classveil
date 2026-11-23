/**
 * JRX-M3-003 multi-handler guarded region: three catch types over one
 * region, exercising the first-match rule and handler entry frames.
 */
public final class TryCatchMulti {
    private TryCatchMulti() {}

    public static String classify(Object value, int[] table, int index) {
        try {
            int probe = table[index];
            if (probe < 0) {
                throw new ClassCastException("negative");
            }
            return Integer.toString(probe);
        } catch (ArrayIndexOutOfBoundsException first) {
            return "bounds";
        } catch (ClassCastException second) {
            return "cast";
        } catch (RuntimeException third) {
            return "runtime";
        }
    }
}
