# What R8 can't see being used. Release builds are minified and obfuscated; these names are looked up at run time.

# JNA calls native code through interfaces and structures that are found by reflection.
-keep class com.sun.jna.** { *; }
-keep class * extends com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
# Desktop-only parts of JNA.
-dontwarn java.awt.**

# The generated UniFFI bindings (JNA again), and the interfaces the app implements for the Rust core to call.
-keep class dev.nimbus.ffi.** { *; }

# libmpv's JNI bridge: native code looks up these classes and methods by name.
-keep class dev.jdtech.mpv.** { *; }

# kotlinx.serialization: the generated serializers of the models read from the core.
-keepattributes *Annotation*, InnerClasses, Signature
-keepclassmembers @kotlinx.serialization.Serializable class dev.nimbus.** {
    *** Companion;
    *** INSTANCE;
    kotlinx.serialization.KSerializer serializer(...);
}
-keep,includedescriptorclasses class dev.nimbus.**$$serializer { *; }

# Crash reports should still name the file and line.
-keepattributes SourceFile, LineNumberTable
