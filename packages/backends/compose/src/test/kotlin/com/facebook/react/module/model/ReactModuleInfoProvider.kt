package com.facebook.react.module.model

fun interface ReactModuleInfoProvider {
    fun getReactModuleInfos(): Map<String, Any>
}
