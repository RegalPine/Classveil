/**
 * Ground-truth fixture for a lookupswitch over a parameter (JLS 14.11).
 * <p>
 * Compiled with {@code javac -g} (Java 8 target, no {@code -parameters}).
 */
public class TruthSwitch {
    public static String describe(int code) {
        switch (code) {
            case 403:
                return "denied";
            case 503:
                return "unavailable";
            default:
                return "unknown";
        }
    }
}
class TruthSwitchDense {
    /** tableswitch with a shared label group and `break`-terminated arms. */
    static int weight(int kind) {
        int result;
        switch (kind) {
            case 1:
                result = 10;
                break;
            case 2:
            case 3:
                result = 20;
                break;
            default:
                result = 0;
        }
        return result;
    }
}
