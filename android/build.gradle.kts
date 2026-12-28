// Top-level build file where you can add configuration options common to all sub-projects/modules.
plugins {
  alias(libs.plugins.android.application) apply false
  alias(libs.plugins.compose.compiler) apply false
}

// Java's test runner cannot load classes from a path with Turkish letters, and this project's folder has some.
if (rootDir.path.any { it.code > 127 }) allprojects {
  layout.buildDirectory = File(System.getProperty("user.home"), ".cache/tk-share/${project.name.replace(' ', '-')}")
}
