import javax.inject.Inject

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

android {
    namespace = "io.github.jingbiaomei.timestack"
    compileSdk {
        // Compose 2026.12 needs Android API 37.1 or newer to compile against.
        version = release(37) { minorApiLevel = 2 }
    }
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "io.github.jingbiaomei.timestack"
        minSdk = 31
        targetSdk = 37
        versionCode = 1
        versionName = "0.0.1"
        ndk { abiFilters += "arm64-v8a" }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            // Test builds only: signed with the debug key until the app has a release key.
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    buildFeatures { compose = true }

    // A language can be chosen for the app apart from the phone's (Settings, Language): every
    // download keeps all the languages, rather than only the phone's.
    bundle { language { enableSplit = false } }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

/**
 * Builds the Rust engine (android/native) for 64-bit ARM with cargo-ndk, always optimised: the
 * test app measures speed. Cargo decides what needs rebuilding, so the task always runs.
 */
abstract class CargoNdkBuild : DefaultTask() {
    @get:Inject abstract val execOps: ExecOperations
    @get:Input abstract val cargo: Property<String>
    @get:Input abstract val ndkDir: Property<String>
    @get:Internal abstract val workspace: DirectoryProperty
    @get:OutputDirectory abstract val outDir: DirectoryProperty

    init {
        outputs.upToDateWhen { false }
    }

    @TaskAction
    fun build() {
        // Start empty, so a library under an old name is not packaged too.
        outDir.get().asFile.deleteRecursively()
        execOps.exec {
            workingDir = workspace.get().asFile
            environment("ANDROID_NDK_HOME", ndkDir.get())
            commandLine(
                cargo.get(), "ndk", "-t", "arm64-v8a", "--platform", "31",
                "-o", outDir.get().asFile.absolutePath,
                "build", "--release", "-p", "timestack-jni",
            )
        }
    }
}

val cargoNdkBuild = tasks.register<CargoNdkBuild>("cargoNdkBuild") {
    val userCargo = File(System.getProperty("user.home"), ".cargo/bin/cargo")
    cargo.set(if (userCargo.exists()) userCargo.absolutePath else "cargo")
    ndkDir.set(androidComponents.sdkComponents.ndkDirectory.map { it.asFile.absolutePath })
    workspace.set(rootProject.layout.projectDirectory.dir(".."))
    outDir.set(layout.buildDirectory.dir("rustJniLibs"))
}

androidComponents {
    onVariants { variant ->
        variant.sources.jniLibs?.addGeneratedSourceDirectory(cargoNdkBuild, CargoNdkBuild::outDir)
    }
}

dependencies {
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.compose.foundation)
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.exifinterface)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
}
