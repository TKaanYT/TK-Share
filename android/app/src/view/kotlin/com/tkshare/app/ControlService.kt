package com.tkshare.app

import com.tkshare.app.core.Message

/** This build only shows the screen: it has no accessibility service and cannot touch or type. */
object ControlService {
    const val AVAILABLE = false
    fun perform(m: Message) = Unit
    fun release() = Unit
}
