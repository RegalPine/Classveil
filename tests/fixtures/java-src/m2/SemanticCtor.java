/**
 * M2 semantic fixture: constructor chaining and field initialization.
 * Exercises super()/this() rules and putfield on uninitializedThis.
 */
public class SemanticCtor {
    private int value;
    private final String label;

    public SemanticCtor() {
        this(42, "default");
    }

    public SemanticCtor(int value, String label) {
        super();
        this.value = value;
        this.label = label;
    }

    public int value() {
        return value;
    }

    public String label() {
        return label;
    }
}