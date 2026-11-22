public class Switches {
    public int dense(int v) {
        switch (v) {
            case 0: return 10;
            case 1: return 11;
            case 2: return 12;
            case 3: return 13;
            case 4: return 14;
            case 5: return 15;
            default: return -1;
        }
    }
    public int sparse(int v) {
        switch (v) {
            case 100: return 1;
            case 1000: return 2;
            case 10000: return 3;
            default: return 0;
        }
    }
    public int text(String v) {
        switch (v) {
            case "a": return 1;
            case "b": return 2;
            default: return 0;
        }
    }
}
