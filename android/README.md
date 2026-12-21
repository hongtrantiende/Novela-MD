# Android shell

The Android app will be Kotlin + Jetpack Compose Material 3, calling the Rust
core through UniFFI. It is intentionally not scaffolded as an empty Gradle
project in the foundation slice; the spike slice adds it together with a real
Rust call, HTTPS/SQLite/HTML/QuickJS proof and device measurements.
