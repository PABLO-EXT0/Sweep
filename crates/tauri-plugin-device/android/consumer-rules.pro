# Tauri finds the plugin class by name and fills the argument classes by field.
-keep class space.vortexmc.sweep.device.** { *; }

# The release build drops constructors that are only called by reflection.
# Without these, WorkManager cannot make its database while the app starts, and
# Sweep closes before its first screen.
-keep class * extends androidx.room.RoomDatabase { <init>(); }
-keep class * extends androidx.work.InputMerger { <init>(); }
