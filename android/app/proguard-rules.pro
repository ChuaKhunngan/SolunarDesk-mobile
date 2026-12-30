# SolunarDesk Mobile — R8 / ProGuard keep rules for JNI & Android platform bridges

# Preserve JNI entry points in NativeMediaBridge (called into libmobile_core.so)
-keep class com.solunardesk.solunardesk_mobile.NativeMediaBridge {
    *;
}

# Preserve Flutter Activity and MethodChannel / hardware input helpers
-keep class com.solunardesk.solunardesk_mobile.MainActivity {
    *;
}
-keep class com.solunardesk.solunardesk_mobile.VideoDecoderSurface {
    *;
}
-keep class com.solunardesk.solunardesk_mobile.AudioDecoderPlayer {
    *;
}
-keep class com.solunardesk.solunardesk_mobile.HardwareInputBridge {
    *;
}
-keep class com.solunardesk.solunardesk_mobile.SecureCredentialStore {
    *;
}

# Keep all native method signatures across classes
-keepclasseswithmembernames,includedescriptorclasses class * {
    native <methods>;
}
