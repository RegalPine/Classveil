/**
 * JRX-M3-003 switch shapes: dense tableswitch, sparse lookupswitch and
 * intentional fall-through arms.
 */
public final class SwitchForms {
    private SwitchForms() {}

    /** Dense 0..4 keys: tableswitch with a shared default arm. */
    public static int tableSwitch(int key) {
        int acc = 0;
        switch (key) {
            case 0:
                acc = 1;
                // fall through on purpose
            case 1:
                acc += 10;
                break;
            case 2:
            case 3:
                acc = 20;
                break;
            default:
                acc = -1;
                break;
        }
        return acc;
    }

    /** Sparse keys 1, 100, 10000: lookupswitch. */
    public static String lookupSwitch(int key) {
        switch (key) {
            case 1:
                return "one";
            case 100:
                return " hundred";
            case 10000:
                return "ten-thousand";
            default:
                return "other";
        }
    }
}
