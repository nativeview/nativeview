package com.facebook.react

import com.facebook.react.bridge.NativeModule
import com.facebook.react.bridge.ReactApplicationContext
import com.facebook.react.module.model.ReactModuleInfoProvider
import com.facebook.react.uimanager.ViewManager

interface ReactPackage {
    fun createNativeModules(reactContext: ReactApplicationContext): List<NativeModule>
    fun createViewManagers(reactContext: ReactApplicationContext): List<ViewManager<*, *>>
}

abstract class BaseReactPackage : ReactPackage {
    abstract fun getModule(name: String, reactContext: ReactApplicationContext): NativeModule?
    abstract fun getReactModuleInfoProvider(): ReactModuleInfoProvider

    override fun createNativeModules(reactContext: ReactApplicationContext): List<NativeModule> = emptyList()
    override fun createViewManagers(reactContext: ReactApplicationContext): List<ViewManager<*, *>> = emptyList()
}
