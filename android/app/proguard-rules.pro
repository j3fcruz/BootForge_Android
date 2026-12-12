# JNI looks these up by name from native code.
-keep class com.patronhubdevs.bootforge.NativeBridge { *; }
-keep interface com.patronhubdevs.bootforge.UsbTransport { *; }
-keep interface com.patronhubdevs.bootforge.ProgressListener { *; }
-keep class * implements com.patronhubdevs.bootforge.UsbTransport { *; }
-keep class * implements com.patronhubdevs.bootforge.ProgressListener { *; }
