plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
    alias(libs.plugins.ksp)
}

// Clé de signature : variables d'environnement (CI) ou ~/.gradle/gradle.properties.
// Toujours signer avec la même clé, sinon Android refuse d'installer les mises à jour.
fun secret(name: String): String? =
    System.getenv(name) ?: providers.gradleProperty(name).orNull

val keystoreFile = secret("VOYAGE_KEYSTORE_FILE")

android {
    namespace = "fr.johanbaskovec.voyage"
    compileSdk {
        version = release(37) { minorApiLevel = 1 }
    }

    defaultConfig {
        applicationId = "fr.johanbaskovec.voyage"
        minSdk = 26
        targetSdk = 36
        versionCode = (System.getenv("GITHUB_RUN_NUMBER") ?: "1").toInt()
        versionName = "0.2.$versionCode"
    }

    signingConfigs {
        if (keystoreFile != null) {
            create("release") {
                storeFile = file(keystoreFile)
                storePassword = secret("VOYAGE_KEYSTORE_PASSWORD")
                keyAlias = secret("VOYAGE_KEY_ALIAS")
                keyPassword = secret("VOYAGE_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        debug {
            applicationIdSuffix = ".debug"
            // HTTP non chiffré autorisé en debug uniquement, pour tester un serveur local.
            manifestPlaceholders["usesCleartextTraffic"] = "true"
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            // Bibliothèques natives de la carte : seulement pour les téléphones ARM en release.
            ndk { abiFilters += listOf("arm64-v8a", "armeabi-v7a") }
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            manifestPlaceholders["usesCleartextTraffic"] = "false"
            if (keystoreFile != null) signingConfig = signingConfigs.getByName("release")
        }
    }

    buildFeatures {
        compose = true
    }

    lint {
        // Règle apportée par une dépendance (Timber), que l'appli n'utilise pas.
        disable += "LogNotTimber"
    }

    testOptions {
        // Robolectric (Android simulé sur la JVM) a besoin des ressources et des assets.
        unitTests.isIncludeAndroidResources = true
        unitTests.all { test ->
            // Test de contrat contre un vrai serveur (voir ApiClientContractTest).
            listOf("VOYAGE_TEST_SERVER", "VOYAGE_TEST_USER", "VOYAGE_TEST_PASSWORD").forEach { name ->
                System.getenv(name)?.let { value -> test.environment(name, value) }
            }
        }
    }

    // Schémas de la base, lus par MigrationTestHelper dans les tests
    // Robolectric (qui ne voit que les assets de l'appli : version debug seulement).
    sourceSets.getByName("debug").assets.srcDir("$projectDir/schemas")

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

// Schéma de la base locale, versionné, pour écrire les migrations.
ksp {
    arg("room.schemaLocation", "$projectDir/schemas")
}

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.ui.tooling.preview)
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.lifecycle.service)
    implementation(libs.androidx.room.runtime)
    implementation(libs.androidx.room.ktx)
    ksp(libs.androidx.room.compiler)
    implementation(libs.androidx.work.runtime.ktx)
    implementation(libs.androidx.datastore.preferences)
    implementation(libs.play.services.location)
    implementation(libs.androidx.fragment.ktx)
    implementation(libs.okhttp)
    implementation(libs.kotlinx.serialization.json)
    implementation(libs.maplibre.android)
    implementation(libs.coil.compose)
    implementation(libs.coil.network.okhttp)
    implementation(libs.androidx.exifinterface)
    implementation(libs.media3.transformer)
    implementation(libs.media3.effect)
    implementation(libs.media3.common)
    debugImplementation(libs.androidx.compose.ui.tooling)
    testImplementation(libs.junit)
    testImplementation(libs.robolectric) {
        // Bibliothèque native de 40 Mo, limitée par Maven Central : les tests
        // utilisent le SQLite « legacy » de Robolectric (robolectric.properties).
        exclude(group = "org.robolectric", module = "nativeruntime-dist-compat")
    }
    testImplementation(libs.androidx.test.core)
    testImplementation(libs.androidx.room.testing)
}
