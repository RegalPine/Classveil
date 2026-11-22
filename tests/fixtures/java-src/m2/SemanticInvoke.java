/**
 * M2 semantic fixture: the five invocation kinds.
 * invokevirtual/invokestatic/invokespecial on core JDK types,
 * invokeinterface on a local interface, invokedynamic via a lambda.
 */
public class SemanticInvoke {
    interface Greeter {
        String greet(String name);
    }

    static String staticHelper(String text) {
        return text.trim();
    }

    String build(String name) {
        StringBuilder builder = new StringBuilder();
        builder.append("hello ");
        builder.append(name);
        Greeter greeter = n -> staticHelper(n);
        return greeter.greet(builder.toString());
    }

    int size(java.util.List<String> list) {
        return list.size();
    }
}