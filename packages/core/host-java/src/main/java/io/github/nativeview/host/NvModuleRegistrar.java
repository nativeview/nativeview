package io.github.nativeview.host;

/**
 * SPI hook discovered lazily via {@link java.util.ServiceLoader} on desktop JVM so standalone
 * Kotlin/Java module JARs can register their lazy default loaders/providers without boilerplate.
 * Android AARs use {@code androidx.startup.Initializer} (which supplies {@code Context}).
 */
public interface NvModuleRegistrar {
    /** Registers lazy default module loaders, providers, and event hubs on {@link NvServiceRegistry}. */
    void register();
}
