plugins {
    id("com.android.application") version "8.7.3"
    id("org.jetbrains.kotlin.android") version "2.0.21"
}
android {
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    namespace = "dev.mvp"
    compileSdk = 35
    defaultConfig {
        applicationId = "dev.mvp"
        minSdk = 28
        targetSdk = 28
        ndk { abiFilters += providers.gradleProperty("abi").getOrElse("x86_64") }
    }
}
