plugins { id("com.android.application"); id("org.jetbrains.kotlin.plugin.compose") }
abstract class BuildCoreTransport : Exec() {
    @get:OutputDirectory
    abstract val libraryDirectory: DirectoryProperty
}

val nativeAbis = providers.gradleProperty("rmusicAndroidAbis").orElse("arm64-v8a,x86_64")
val nativeLibraries = layout.buildDirectory.dir("generated/core-transport/" + nativeAbis.get().replace(',', '-'))
val androidSdk = androidComponents.sdkComponents.sdkDirectory
val buildCoreTransport = tasks.register<BuildCoreTransport>("buildCoreTransport") {
    val repo = rootProject.projectDir.parentFile
    val script = rootProject.file("script/build-native-core.sh")
    inputs.files(script, repo.resolve("Cargo.toml"), repo.resolve("Cargo.lock"))
    inputs.dir(repo.resolve("crates/remote/src"))
    inputs.file(repo.resolve("crates/remote/Cargo.toml"))
    inputs.dir(rootProject.file("../crates/android-core"))
    inputs.property("abis", nativeAbis)
    inputs.property("profile", providers.environmentVariable("RMUSIC_RUST_PROFILE").orElse("dev"))
    libraryDirectory.set(nativeLibraries)
    doFirst {
        commandLine("bash", script, androidSdk.get().asFile, libraryDirectory.get().asFile, nativeAbis.get())
    }
}
android {
    namespace="com.rmusic.nativeapp"; compileSdk=36
    defaultConfig { applicationId="com.rmusic.android"; minSdk=26; targetSdk=36; versionCode=providers.environmentVariable("RMUSIC_BUILD").orElse("10000").get().toInt(); versionName=providers.environmentVariable("RMUSIC_VERSION").orElse("0.4.29").get(); testInstrumentationRunner="androidx.test.runner.AndroidJUnitRunner" }
    buildFeatures { compose=true; buildConfig=true }
    compileOptions { sourceCompatibility=JavaVersion.VERSION_17; targetCompatibility=JavaVersion.VERSION_17 }
    buildTypes { getByName("debug") { applicationIdSuffix = ".dev" }; getByName("release") { isMinifyEnabled=true; proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt")) } }
}
androidComponents.onVariants { variant ->
    variant.sources.jniLibs?.addGeneratedSourceDirectory(buildCoreTransport, BuildCoreTransport::libraryDirectory)
}
dependencies {
    implementation("androidx.documentfile:documentfile:1.1.0")
    implementation(project(":core-client")); implementation(project(":media"))
    implementation(platform("androidx.compose:compose-bom:2025.12.00"))
    implementation("androidx.activity:activity-compose:1.12.4")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("androidx.compose.ui:ui-tooling-preview")
    debugImplementation("androidx.compose.ui:ui-tooling")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.10.0")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.10.0")
    implementation("io.coil-kt.coil3:coil-compose:3.3.0")
    implementation("io.coil-kt.coil3:coil-network-okhttp:3.3.0")
    implementation("io.coil-kt.coil3:coil-network-cache-control:3.3.0")
    implementation("androidx.palette:palette-ktx:1.0.0")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation(platform("androidx.compose:compose-bom:2025.12.00"))
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}
