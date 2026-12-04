package io.github.nativeview.buildlogic;

import com.vanniktech.maven.publish.AndroidSingleVariantLibrary;
import com.vanniktech.maven.publish.JavaLibrary;
import com.vanniktech.maven.publish.JavadocJar;
import com.vanniktech.maven.publish.MavenPublishBaseExtension;
import java.util.Locale;
import org.gradle.api.GradleException;
import org.gradle.api.InvalidUserDataException;
import org.gradle.api.Plugin;
import org.gradle.api.Project;
import org.gradle.api.component.AdhocComponentWithVariants;
import org.gradle.api.component.ConfigurationVariantDetails;
import org.gradle.api.provider.ProviderFactory;
import org.gradle.api.publish.PublishingExtension;
import org.gradle.api.publish.VariantVersionMappingStrategy;
import org.gradle.api.publish.maven.MavenPublication;
import org.gradle.api.tasks.TaskProvider;
import org.gradle.api.tasks.bundling.Jar;
import org.gradle.api.tasks.javadoc.Javadoc;
import org.gradle.external.javadoc.StandardJavadocDocletOptions;

/**
 * Shared Maven Central publishing convention plugin ({@code nativeview.maven-publish}) applying
 * {@code com.vanniktech.maven.publish} 0.35.0 (for Gradle 8.13 {@code -c} compatibility) with
 * Central Portal automatic release, GPG signing (required for Maven Central publishing; skipped
 * locally for {@code publishToMavenLocal} when no signing key is present),
 * {@code io.github.nativeview} coordinates, testFixtures variant stripping, and standard
 * MIT/Apache-2.0 POM metadata.
 */
public final class NativeViewMavenPublishPlugin implements Plugin<Project> {
    private static final String GROUP_ID = "io.github.nativeview";
    private static final String DEFAULT_VERSION = "0.1.0";
    private static final String REPO_URL = "https://github.com/nativeview/nativeview";

    @Override
    public void apply(Project project) {
        project.getPluginManager().apply("com.vanniktech.maven.publish.base");

        ProviderFactory providers = project.getProviders();
        String nvVersion = providers.gradleProperty("nativeviewVersion").getOrElse(DEFAULT_VERSION);

        project.setGroup(GROUP_ID);
        project.setVersion(nvVersion);

        // Generated Java ABI files carry Rust-style doc comments (`&`, `<Type>`); keep real Javadoc
        // generation enabled for Maven Central without failing JDK 21's strict HTML doclint.
        project.getTasks().withType(Javadoc.class).configureEach(javadoc -> {
            if (javadoc.getOptions() instanceof StandardJavadocDocletOptions opts) {
                opts.addStringOption("Xdoclint:none", "-quiet");
            }
        });

        MavenPublishBaseExtension publishing =
                project.getExtensions().getByType(MavenPublishBaseExtension.class);

        if (project.getPluginManager().hasPlugin("com.android.library")) {
            // Avoid AGP 8.8.2's bundled Dokka 1.x crash on Kotlin 2.1.10 Compose bytecode while
            // still publishing release AAR + `-sources.jar` + Maven Central-compliant `-javadoc.jar`.
            publishing.configure(new AndroidSingleVariantLibrary("release", true, false));
        } else if (project.getPluginManager().hasPlugin("java-library")) {
            publishing.configure(new JavaLibrary(new JavadocJar.Javadoc(), true));
        } else {
            publishing.configureBasedOnAppliedPlugins();
        }

        publishing.publishToMavenCentral(true);

        boolean hasSigningKey =
                isNonBlank(providers.gradleProperty("signingInMemoryKey").getOrNull())
                        || isNonBlank(providers.gradleProperty("signingInMemoryKeyId").getOrNull())
                        || isNonBlank(providers.gradleProperty("signing.keyId").getOrNull())
                        || isNonBlank(System.getenv("ORG_GRADLE_PROJECT_signingInMemoryKey"));
        if (hasSigningKey) {
            publishing.signAllPublications();
        }

        project.getGradle().getTaskGraph().whenReady(graph -> {
            boolean publishingCentral = graph.getAllTasks().stream()
                    .anyMatch(t -> t.getName().toLowerCase(Locale.ROOT).contains("mavencentral"));
            if (publishingCentral && !hasSigningKey) {
                throw new GradleException(
                        "GPG signing key is required for Maven Central publishing "
                                + "(set ORG_GRADLE_PROJECT_signingInMemoryKey or signingInMemoryKey / signing.keyId). "
                                + "Refusing unsigned upload.");
            }
        });

        // Strip all testFixtures outgoing variants so `-test-fixtures` jars/aars and test-only
        // dependencies (`junit`, `robolectric`) never leak into production Maven Central POMs.
        // Run in `projectsEvaluated` so AGP has finished attaching `releaseTestFixturesVariant*`
        // configurations to its `release` AdhocComponentWithVariants during `afterEvaluate`.
        project.getGradle().projectsEvaluated(gradle ->
                project.getComponents().withType(AdhocComponentWithVariants.class).all(component ->
                        project.getConfigurations().all(config -> {
                            if (config.getName().toLowerCase(Locale.ROOT).contains("testfixtures")) {
                                try {
                                    component.withVariantsFromConfiguration(
                                            config, ConfigurationVariantDetails::skip);
                                } catch (InvalidUserDataException ignored) {
                                    // Configuration is not an outgoing variant of this component.
                                }
                            }
                        })));

        publishing.coordinates(GROUP_ID, project.getName(), nvVersion);

        publishing.pom(pom -> {
            pom.getName().set(project.getName());
            pom.getDescription().set(project.provider(() -> {
                String desc = project.getDescription();
                return isNonBlank(desc)
                        ? desc
                        : "NativeView " + project.getName() + " runtime and UI module for JVM/Android.";
            }));
            pom.getInceptionYear().set("2026");
            pom.getUrl().set(REPO_URL);

            pom.licenses(licenses -> {
                licenses.license(license -> {
                    license.getName().set("MIT License");
                    license.getUrl().set("https://opensource.org/licenses/MIT");
                    license.getDistribution().set("https://opensource.org/licenses/MIT");
                });
                licenses.license(license -> {
                    license.getName().set("Apache License, Version 2.0");
                    license.getUrl().set("https://www.apache.org/licenses/LICENSE-2.0.txt");
                    license.getDistribution().set("https://www.apache.org/licenses/LICENSE-2.0.txt");
                });
            });

            pom.developers(developers -> developers.developer(dev -> {
                dev.getId().set("nativeview");
                dev.getName().set("NativeView Contributors");
                dev.getUrl().set(REPO_URL);
            }));

            pom.scm(scm -> {
                scm.getUrl().set(REPO_URL);
                scm.getConnection().set("scm:git:git://github.com/nativeview/nativeview.git");
                scm.getDeveloperConnection().set("scm:git:ssh://git@github.com/nativeview/nativeview.git");
            });
        });

        // Stamp resolved versions into published POM and Gradle Module Metadata for internal
        // versionless `io.github.nativeview:*` coordinates and BOM-managed dependencies.
        TaskProvider<Jar> androidJavadocJar = project.getPluginManager().hasPlugin("com.android.library")
                ? project.getTasks().register("nativeviewEmptyJavadocJar", Jar.class, jar ->
                        jar.getArchiveClassifier().set("javadoc"))
                : null;
        project.getExtensions().configure(PublishingExtension.class, publishingExt ->
                publishingExt.getPublications().withType(MavenPublication.class).configureEach(pub -> {
                    if (androidJavadocJar != null) {
                        pub.artifact(androidJavadocJar);
                    }
                    pub.versionMapping(vm -> {
                        if (project.getPluginManager().hasPlugin("com.android.library")) {
                            vm.usage("java-api", s -> s.fromResolutionOf("releaseCompileClasspath"));
                            vm.usage("java-runtime", s -> s.fromResolutionOf("releaseRuntimeClasspath"));
                        } else {
                            vm.allVariants(VariantVersionMappingStrategy::fromResolutionResult);
                        }
                    });
                }));
    }

    private static boolean isNonBlank(String s) {
        return s != null && !s.trim().isEmpty();
    }
}
