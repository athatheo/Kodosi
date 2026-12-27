# libonyx_pen_touch_reader registers methods and invokes the point callback by name.
-keep class com.onyx.android.sdk.pen.RawInputReader {
    native <methods>;
    public void onTouchPointReceived(...);
}

# Serialization metadata on TouchPointList. The reader does not serialize lists.
-dontwarn org.nustaq.serialization.annotations.Flat
