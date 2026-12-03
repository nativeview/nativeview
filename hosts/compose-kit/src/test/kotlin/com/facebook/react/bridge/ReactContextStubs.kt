package com.facebook.react.bridge

import android.content.Context
import android.content.ContextWrapper

interface NativeModule

class ReactApplicationContext(base: Context) : ContextWrapper(base)
