package example;

import java.nio.charset.StandardCharsets;

class ValueArrays {
    // A byte[] or char[] result is one value; an empty one is a different valid value.
    byte[] encoded(String text) {
        if (text == null) {
            return null;
        }
        return text.getBytes(StandardCharsets.UTF_8);
    }

    char[] secret(String text) {
        return text == null ? null : text.toCharArray();
    }

    // Other arrays hold items, and so does an array of byte[] values.
    int[] ports(boolean known) {
        if (!known) {
            return null; // expect: java.return-null-collection
        }
        return new int[0];
    }

    byte[][] chunks(boolean known) {
        if (!known) {
            return null; // expect: java.return-null-collection
        }
        return new byte[0][];
    }
}
