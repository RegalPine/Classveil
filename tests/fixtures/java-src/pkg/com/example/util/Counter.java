package com.example.util;

/**
 * Second package of the packaged fixture (DT-029): one folder is a grouping the
 * reader could mistake for a flat list, two folders prove the tree splits.
 */
public class Counter {
    private int total;

    public void bump() {
        total = total + 1;
    }

    public int total() {
        return total;
    }
}
