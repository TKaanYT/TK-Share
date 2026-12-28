package com.tkshare.app

import android.text.format.DateFormat
import android.text.format.DateUtils
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay

class ScreenModel(
    val pcName: String?, val code: String?, val share: ShareState,
    val allowControl: Boolean, val controlService: Boolean, val shareSound: Boolean,
    val history: List<Pair<Long, String>>, val scannedName: String?, val badCode: Boolean,
)

interface ScreenActions {
    fun scan(); fun acceptScan(); fun rejectScan(); fun start(); fun stop(); fun forget()
    fun setControl(on: Boolean); fun setSound(on: Boolean); fun openControlSettings(); fun openAppInfo()
}

private val Green = Color(0xFF2FBF71)
private val Amber = Color(0xFFE8A33D)
private val Dark = darkColorScheme(
    primary = Color(0xFF7FB4FF), onPrimary = Color(0xFF08234A), background = Color(0xFF0E1116), surface = Color(0xFF0E1116),
    surfaceContainer = Color(0xFF181D25), onSurface = Color(0xFFE8ECF2), onSurfaceVariant = Color(0xFF9AA5B4), onBackground = Color(0xFFE8ECF2),
)
private val Light = lightColorScheme(
    primary = Color(0xFF1F5FBF), onPrimary = Color.White, background = Color(0xFFF4F6F9), surface = Color(0xFFF4F6F9),
    surfaceContainer = Color.White, onSurface = Color(0xFF161B22), onSurfaceVariant = Color(0xFF5B6675), onBackground = Color(0xFF161B22),
)

@Composable
fun MainScreen(m: ScreenModel, a: ScreenActions) = MaterialTheme(if (isSystemInDarkTheme()) Dark else Light) {
    var forget by remember { mutableStateOf(false) }
    Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        // On a tablet or a turned phone the cards stay readable instead of stretching.
        Column(Modifier.verticalScroll(rememberScrollState()).safeDrawingPadding().padding(20.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Column(Modifier.widthIn(max = 560.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
            Text(stringResource(R.string.app_name), Modifier.padding(horizontal = 4.dp), fontSize = 26.sp, fontWeight = FontWeight.SemiBold)
            StatusCard(m, a)
            if (m.pcName != null) SoundCard(m, a)
            if (m.pcName != null) ControlCard(m, a)
            if (m.history.isNotEmpty()) HistoryCard(m)
            if (m.pcName != null) Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                val each = Modifier.weight(1f).height(48.dp)
                val colors = ButtonDefaults.filledTonalButtonColors(MaterialTheme.colorScheme.surfaceContainer, MaterialTheme.colorScheme.onSurface)
                if (!m.share.sharing) FilledTonalButton(a::scan, each, colors = colors) { Text(stringResource(R.string.pair_other), maxLines = 1) }
                FilledTonalButton({ forget = true }, each, colors = colors) {
                    Text(stringResource(R.string.forget), color = MaterialTheme.colorScheme.error, maxLines = 1)
                }
            }
        }
        }
    }
    if (m.scannedName != null) Ask(
        stringResource(R.string.accept_title, m.scannedName),
        stringResource(if (m.pcName == null) R.string.accept_text else R.string.accept_replace_text, m.pcName.orEmpty()),
        stringResource(R.string.accept), a::acceptScan, a::rejectScan)
    if (m.badCode) Ask(stringResource(R.string.bad_code_title), stringResource(R.string.bad_code_text), stringResource(R.string.scan_again),
        { a.rejectScan(); a.scan() }, a::rejectScan)
    if (forget) Ask(stringResource(R.string.forget_title, m.pcName.orEmpty()), stringResource(R.string.forget_text), stringResource(R.string.forget),
        { forget = false; a.forget() }, { forget = false })
}

@Composable
private fun Ask(title: String, text: String, yes: String, onYes: () -> Unit, onNo: () -> Unit) = AlertDialog(
    onDismissRequest = onNo, title = { Text(title) }, text = { Text(text) },
    confirmButton = { Button(onYes) { Text(yes) } }, dismissButton = { TextButton(onNo) { Text(stringResource(R.string.cancel)) } },
)

@Composable
private fun Panel(content: @Composable ColumnScope.() -> Unit) = Column(
    Modifier.fillMaxWidth().clip(RoundedCornerShape(20.dp)).background(MaterialTheme.colorScheme.surfaceContainer).padding(20.dp),
    verticalArrangement = Arrangement.spacedBy(12.dp), content = content,
)

@Composable
private fun Quiet(text: String) = Text(text, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp, lineHeight = 20.sp)

@Composable
private fun Fact(label: String, value: String, mono: Boolean = false) = Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
    Quiet(label)
    Text(value, fontSize = 15.sp, fontWeight = FontWeight.Medium, fontFamily = if (mono) FontFamily.Monospace else null)
}

@Composable
private fun StatusCard(m: ScreenModel, a: ScreenActions) = Panel {
    val c = m.share.connection
    val (dot, title) = when {
        c != null -> Green to stringResource(R.string.state_connected)
        m.share.sharing -> Amber to stringResource(R.string.state_waiting)
        m.pcName != null -> MaterialTheme.colorScheme.onSurfaceVariant to stringResource(R.string.state_ready)
        else -> MaterialTheme.colorScheme.onSurfaceVariant to stringResource(R.string.state_unpaired)
    }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Box(Modifier.size(10.dp).clip(CircleShape).background(dot))
        Text(title, color = dot, fontWeight = FontWeight.Medium, fontSize = 14.sp)
    }
    Text(c?.pcName ?: m.pcName ?: stringResource(R.string.unpaired_title), fontSize = 22.sp, fontWeight = FontWeight.SemiBold)
    if (m.pcName == null) {
        Quiet(stringResource(R.string.unpaired_text))
        for ((i, step) in listOf(R.string.step_1, R.string.step_2, R.string.step_3).withIndex())
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(26.dp).clip(CircleShape).background(MaterialTheme.colorScheme.background), Alignment.Center) { Text("${i + 1}", fontSize = 13.sp) }
                Text(stringResource(step), fontSize = 15.sp, lineHeight = 21.sp)
            }
        Spacer(Modifier.height(4.dp))
    }
    if (c != null) {
        Fact(stringResource(R.string.fact_address), c.address)
        Fact(stringResource(R.string.fact_time), elapsed(c.since))
    } else if (m.share.sharing) {
        Quiet(stringResource(R.string.waiting_text))
        m.share.address?.let { Fact(stringResource(R.string.fact_own_address), it) }
    }
    if (m.code != null) Fact(stringResource(R.string.fact_code), m.code, mono = true)
    if (m.share.rejected > 0) Text(stringResource(R.string.rejected, m.share.rejected), color = Amber, fontSize = 14.sp)
    m.share.error?.let { Text(it, color = Amber, fontSize = 14.sp) }
    val big = Modifier.fillMaxWidth().height(52.dp)
    when {
        m.pcName == null -> Button(a::scan, big) { Text(stringResource(R.string.scan), fontSize = 16.sp) }
        m.share.sharing -> Button(a::stop, big, colors = ButtonDefaults.buttonColors(MaterialTheme.colorScheme.error, MaterialTheme.colorScheme.onError)) {
            Text(stringResource(R.string.stop), fontSize = 16.sp)
        }
        else -> Button(a::start, big) { Text(stringResource(R.string.start), fontSize = 16.sp) }
    }
}

@Composable
private fun elapsed(since: Long): String {
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(since) { while (true) { now = System.currentTimeMillis(); delay(1000) } }
    return DateUtils.formatElapsedTime(maxOf(0, now - since) / 1000)
}

@Composable
private fun SoundCard(m: ScreenModel, a: ScreenActions) = Panel {
    Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        Text(stringResource(R.string.sound_title), fontSize = 17.sp, fontWeight = FontWeight.Medium, modifier = Modifier.weight(1f))
        Switch(m.shareSound, a::setSound)
    }
    Quiet(stringResource(if (m.shareSound) R.string.sound_on else R.string.sound_off))
}

@Composable
private fun ControlCard(m: ScreenModel, a: ScreenActions) = Panel {
    if (!ControlService.AVAILABLE) {
        Text(stringResource(R.string.control_title), fontSize = 17.sp, fontWeight = FontWeight.Medium)
        Quiet(stringResource(R.string.control_missing))
        Quiet(stringResource(R.string.control_missing_how))
        return@Panel
    }
    Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        Text(stringResource(R.string.control_title), fontSize = 17.sp, fontWeight = FontWeight.Medium, modifier = Modifier.weight(1f))
        // A switch only once it can really switch something.
        if (m.controlService) Switch(m.allowControl, a::setControl)
    }
    if (m.controlService) return@Panel Quiet(stringResource(if (m.allowControl) R.string.control_on else R.string.control_off))
    Quiet(stringResource(R.string.control_needs_service))
    OutlinedButton({ a.setControl(true); a.openControlSettings() }, Modifier.fillMaxWidth().height(48.dp)) { Text(stringResource(R.string.control_open)) }
    Quiet(stringResource(R.string.control_restricted))
    TextButton(a::openAppInfo, contentPadding = PaddingValues(0.dp)) { Text(stringResource(R.string.control_app_info)) }
}

@Composable
private fun HistoryCard(m: ScreenModel) = Panel {
    val context = LocalContext.current
    Text(stringResource(R.string.history_title), fontSize = 17.sp, fontWeight = FontWeight.Medium)
    for ((time, address) in m.history)
        Fact(DateFormat.getMediumDateFormat(context).format(time) + " " + DateFormat.getTimeFormat(context).format(time), address)
}
