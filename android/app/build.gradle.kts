import java.util.Properties

plugins {
  alias(libs.plugins.android.application)
  alias(libs.plugins.compose.compiler)
}

// The release key stays outside the project: storeFile, storePassword, keyAlias, keyPassword.
val signing = File(System.getProperty("user.home"), ".tk-share/signing.properties").takeIf { it.isFile }
  ?.let { f -> Properties().apply { f.inputStream().use(::load) } }

android {
  namespace = "com.tkshare.app"
  compileSdk = 36
  defaultConfig {
    applicationId = "com.tkshare.app"
    minSdk = 29
    targetSdk = 36
    versionCode = 2
    versionName = "1.1.0"
  }

  signingConfigs {
    if (signing != null) create("release") {
      storeFile = File(signing.getProperty("storeFile"))
      storePassword = signing.getProperty("storePassword")
      keyAlias = signing.getProperty("keyAlias")
      keyPassword = signing.getProperty("keyPassword")
    }
  }

  // Same app, same key, so "control" installs over "view" and keeps the pairing.
  // Play Protect blocks downloaded apps that contain an accessibility service, so only "control" has one.
  flavorDimensions += "mode"
  productFlavors {
    create("view") { dimension = "mode"; isDefault = true }
    create("control") { dimension = "mode" }
  }

  buildTypes {
    release {
      isMinifyEnabled = true
      isShrinkResources = true
      proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
      signingConfig = signingConfigs.getByName(if (signing != null) "release" else "debug")
    }
  }
  compileOptions {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
  }
  buildFeatures {
    compose = true
    aidl = false
    buildConfig = false
    shaders = false
  }

  packaging {
    resources {
      excludes += "/META-INF/{AL2.0,LGPL2.1}"
    }
  }
}

kotlin {
  jvmToolchain(17)
}

dependencies {
  implementation(platform(libs.androidx.compose.bom))
  implementation(libs.androidx.core.ktx)
  implementation(libs.androidx.activity.compose)
  implementation(libs.androidx.lifecycle.runtime.compose)
  implementation(libs.androidx.compose.ui)
  implementation(libs.androidx.compose.material3)
  implementation("com.journeyapps:zxing-android-embedded:4.3.0")

  testImplementation(libs.junit)
}
