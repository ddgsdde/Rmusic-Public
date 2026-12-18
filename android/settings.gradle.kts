pluginManagement {
    repositories {
        google { content { excludeGroupByRegex("org[.]jetbrains[.].*") } }
        mavenCentral()
        gradlePluginPortal()
    }
    resolutionStrategy {
        eachPlugin {
            // Resolve the implementation directly without a separate Compose marker lookup.
            if (requested.id.id == "org.jetbrains.kotlin.plugin.compose" && requested.version != null) {
                useModule("org.jetbrains.kotlin:compose-compiler-gradle-plugin:${requested.version}")
            }
        }
    }
}
dependencyResolutionManagement { repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS); repositories { google(); mavenCentral() } }
rootProject.name = "RMusicAndroid"
include(":app", ":core-client", ":media")
