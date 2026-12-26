plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "app.retrolibrary.companion"
    compileSdk = 35

    defaultConfig {
        applicationId = "app.retrolibrary.companion"
        minSdk = 26
        targetSdk = 34
        versionCode = 18
        versionName = "0.5.11"
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            // Signed with the debug key so the APK installs without extra setup.
            signingConfig = signingConfigs.getByName("debug")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
    // Calls that the oldest supported Android does not have stop the release build.
    lint { fatal += "NewApi" }
}

dependencies {
    testImplementation("junit:junit:4.13.2")
}
