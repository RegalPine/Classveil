import java.util.HashMap;
import java.util.Map;
public class StaticInit {
    private static final Map<String, Integer> TABLE = new HashMap<>();
    private final int id;
    static { TABLE.put("a", 1); TABLE.put("b", 2); }
    { id = TABLE.size(); }
    public StaticInit() { }
    public int id() { return id; }
}
