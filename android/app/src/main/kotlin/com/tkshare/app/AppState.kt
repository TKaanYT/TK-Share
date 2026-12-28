package com.tkshare.app

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update

data class Connection(val pcName: String, val address: String, val since: Long)

data class ShareState(
    val sharing: Boolean = false,
    val connection: Connection? = null,
    val address: String? = null,
    val rejected: Int = 0,
    val error: String? = null,
)

object AppState {
    val share = MutableStateFlow(ShareState())
    /** Whether Android currently has our control service switched on. */
    val controlService = MutableStateFlow(false)
    fun edit(f: (ShareState) -> ShareState) = share.update(f)
}
