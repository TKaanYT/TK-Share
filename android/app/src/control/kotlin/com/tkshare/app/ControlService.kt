package com.tkshare.app

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.accessibilityservice.GestureDescription.StrokeDescription
import android.graphics.Path
import android.graphics.Point
import android.media.AudioManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.KeyEvent
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import com.tkshare.app.core.Message
import com.tkshare.app.core.Protocol
import java.nio.ByteBuffer

/**
 * Turns the paired PC's mouse and keyboard into touches and typing.
 * It listens to no accessibility events; ShareService is its only caller.
 */
class ControlService : AccessibilityService() {
    private val main = Handler(Looper.getMainLooper())
    private val finger by lazy { Finger() }
    private var wheel: Point? = null
    private val liftWheel = Runnable { wheel = null; finger.up() }

    override fun onServiceConnected() { instance = this; AppState.controlService.value = true; ShareService.settingsChanged() }
    override fun onAccessibilityEvent(event: AccessibilityEvent?) = Unit
    override fun onInterrupt() = Unit
    override fun onDestroy() {
        instance = null
        AppState.controlService.value = false
        ShareService.settingsChanged()
        super.onDestroy()
    }

    private fun handle(m: Message) {
        val b = ByteBuffer.wrap(m.body)
        when (m.type) {
            Protocol.TOUCH -> {
                val action = b.get().toInt(); val p = point(b)
                if (wheel != null) { main.removeCallbacks(liftWheel); liftWheel.run() }
                when (action) { 0 -> finger.down(p); 1 -> finger.move(p); 2 -> { finger.move(p); finger.up() } }
            }
            Protocol.SCROLL -> scroll(point(b), b.short.toInt(), b.short.toInt())
            Protocol.TEXT -> type(String(m.body))
            Protocol.KEY -> key(b.get().toInt())
        }
    }

    /** Positions travel as 0..65535 of the screen, so both ends may use any resolution. */
    private fun point(b: ByteBuffer): Point {
        val s = screenSize(this)
        fun at(max: Int) = ((b.short.toInt() and 0xffff) / 65535f * (max - 1)).toInt()
        return Point(at(s.x), at(s.y))
    }

    /** The wheel becomes a finger drag that lifts shortly after the wheel stops. */
    private fun scroll(at: Point, dx: Int, dy: Int) {
        val s = screenSize(this)
        val from = wheel ?: Point(at).also(finger::down)
        val to = Point(from.x + dx, from.y + dy)
        main.removeCallbacks(liftWheel)
        if (to.x !in 0 until s.x || to.y !in s.y / 20 until s.y * 19 / 20) { liftWheel.run(); return }
        finger.move(to)
        wheel = to
        main.postDelayed(liftWheel, 120)
    }

    private fun key(code: Int) {
        when (code) {
            1 -> performGlobalAction(GLOBAL_ACTION_BACK)
            2 -> performGlobalAction(GLOBAL_ACTION_HOME)
            3 -> performGlobalAction(GLOBAL_ACTION_RECENTS)
            4 -> volume(AudioManager.ADJUST_RAISE)
            5 -> volume(AudioManager.ADJUST_LOWER)
            6 -> press(KeyEvent.KEYCODE_ENTER)
            7 -> press(KeyEvent.KEYCODE_DEL)
            8 -> press(KeyEvent.KEYCODE_FORWARD_DEL)
            9 -> press(KeyEvent.KEYCODE_DPAD_LEFT)
            10 -> press(KeyEvent.KEYCODE_DPAD_RIGHT)
            11 -> press(KeyEvent.KEYCODE_DPAD_UP)
            12 -> press(KeyEvent.KEYCODE_DPAD_DOWN)
            13 -> press(KeyEvent.KEYCODE_TAB)
            14 -> performGlobalAction(GLOBAL_ACTION_NOTIFICATIONS)
        }
    }

    private fun volume(direction: Int) =
        getSystemService(AudioManager::class.java).adjustSuggestedStreamVolume(direction, AudioManager.USE_DEFAULT_STREAM_TYPE, AudioManager.FLAG_SHOW_UI)

    private fun type(text: String) {
        if (Build.VERSION.SDK_INT >= 33) inputMethod?.currentInputConnection?.commitText(text, 1, null)
        else editField { old, start, end -> old.replaceRange(start, end, text) to start + text.length }
    }

    private fun press(code: Int) {
        if (Build.VERSION.SDK_INT >= 33) {
            val c = inputMethod?.currentInputConnection ?: return
            c.sendKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, code)); c.sendKeyEvent(KeyEvent(KeyEvent.ACTION_UP, code))
        } else when (code) {
            KeyEvent.KEYCODE_DEL -> editField { old, s, e ->
                val from = if (s == e) maxOf(0, s - 1) else s
                old.removeRange(from, e) to from
            }
            KeyEvent.KEYCODE_ENTER -> {
                val n = findFocus(AccessibilityNodeInfo.FOCUS_INPUT) ?: return
                if (n.isMultiLine) type("\n")
                else if (Build.VERSION.SDK_INT >= 30) n.performAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_IME_ENTER.id)
            }
        }
    }

    /** Android 10-12 have no direct typing; the focused field's text is replaced instead. */
    private fun editField(edit: (old: String, start: Int, end: Int) -> Pair<String, Int>) {
        val node = findFocus(AccessibilityNodeInfo.FOCUS_INPUT) ?: return
        val old = if (node.isShowingHintText) "" else node.text?.toString().orEmpty()
        val a = node.textSelectionStart.let { if (it in 0..old.length) it else old.length }
        val b = node.textSelectionEnd.let { if (it in 0..old.length) it else old.length }
        val (text, cursor) = edit(old, minOf(a, b), maxOf(a, b))
        node.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, Bundle().apply {
            putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text)
        })
        node.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, Bundle().apply {
            putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, cursor)
            putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, cursor)
        })
    }

    /** A live finger: short strokes chained together, always catching up to the newest position. */
    private inner class Finger {
        private val waiting = ArrayDeque<Pair<Char, Point>>()
        private var stroke: StrokeDescription? = null
        private var last = Point()
        private var busy = false

        fun down(p: Point) { if (stroke != null || waiting.isNotEmpty()) up(); waiting.add('d' to p); pump() }
        fun move(p: Point) { waiting.add('m' to p); pump() }
        fun up() { waiting.add('u' to last); pump() }

        private fun pump() {
            while (!busy) {
                val (kind, p) = waiting.removeFirstOrNull() ?: return
                val current = stroke
                val path = Path()
                val next = when {
                    kind == 'd' && current == null -> { path.moveTo(p.x.toFloat(), p.y.toFloat()); last = p; StrokeDescription(path, 0, 1, true) }
                    kind == 'm' && current != null -> {
                        path.moveTo(last.x.toFloat(), last.y.toFloat())
                        var to = p
                        path.lineTo(to.x.toFloat(), to.y.toFloat())
                        while (waiting.firstOrNull()?.first == 'm') { to = waiting.removeFirst().second; path.lineTo(to.x.toFloat(), to.y.toFloat()) }
                        if (to == last) continue
                        last = to
                        current.continueStroke(path, 0, 12, true)
                    }
                    kind == 'u' && current != null -> { path.moveTo(last.x.toFloat(), last.y.toFloat()); current.continueStroke(path, 0, 1, false) }
                    else -> continue
                }
                stroke = if (kind == 'u') null else next
                busy = true
                val sent = dispatchGesture(GestureDescription.Builder().addStroke(next).build(), object : GestureResultCallback() {
                    override fun onCompleted(g: GestureDescription?) { busy = false; pump() }
                    // The owner touched the phone: their finger wins.
                    override fun onCancelled(g: GestureDescription?) = reset()
                }, main)
                if (!sent) reset()
            }
        }

        private fun reset() { busy = false; stroke = null; waiting.clear() }
    }

    companion object {
        const val AVAILABLE = true
        @Volatile private var instance: ControlService? = null
        fun perform(m: Message) { instance?.run { main.post { runCatching { handle(m) } } } }
        /** Never leave a finger pressed when the PC goes away. */
        fun release() { instance?.run { main.post { wheel = null; finger.up() } } }
    }
}
