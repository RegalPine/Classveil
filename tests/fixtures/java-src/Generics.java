import java.util.List;
import java.util.ArrayList;
public class Generics<T extends Comparable<T>> {
    private final List<T> items = new ArrayList<>();
    public void add(T item) { items.add(item); }
    public T max() {
        T best = null;
        for (T item : items) { if (best == null || item.compareTo(best) > 0) best = item; }
        return best;
    }
    public static <U> U first(List<? extends U> list) { return list.isEmpty() ? null : list.get(0); }
    public List<? super T> sink() { return new ArrayList<Object>(); }
}
