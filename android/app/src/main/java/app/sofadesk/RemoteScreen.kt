package app.sofadesk

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/** Pixels of finger movement per scroll step. */
private const val SCROLL_PIXELS = 60f
/** A touch shorter than this, that barely moves, is a tap (a click). */
private const val TAP_MILLIS = 250L

/** The remote: buttons, touchpad, click buttons and a typing box. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun RemoteScreen(model: SofaViewModel) {
    val focus = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    // Drops the on-screen keyboard so the touchpad is fully visible again.
    val hideKeyboard = {
        keyboard?.hide()
        focus.clearFocus()
    }
    Column(Modifier.fillMaxSize().padding(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                model.pcName,
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.weight(1f).padding(start = 8.dp),
            )
            TextButton(onClick = { model.showDevices() }) { Text("Devices") }
        }

        // The fork's buttons first, then the browser buttons.
        FlowRow(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            model.buttons.forEach { button ->
                FilledTonalButton(
                    onClick = { model.send(Action.Button(button.id)) },
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                ) { Text(button.label) }
            }
        }

        Touchpad(
            onMove = { model.send(Action.Move(it.x, it.y)) },
            onScroll = { model.send(Action.Scroll(it.x, it.y)) },
            onTap = { model.send(Action.Click("left")) },
            onTwoFingerTap = { model.send(Action.Click("right")) },
            onTouch = hideKeyboard,
            modifier = Modifier.weight(1f).fillMaxWidth(),
        )

        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { model.send(Action.Click("left")) }, modifier = Modifier.weight(1f)) {
                Text("Left click")
            }
            Button(onClick = { model.send(Action.Click("right")) }, modifier = Modifier.weight(1f)) {
                Text("Right click")
            }
        }

        TypingRow(model, hideKeyboard)
        model.status?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    }
}

/** A text box: text is typed on the PC when sent; Enter and Backspace keys. */
@Composable
private fun TypingRow(model: SofaViewModel, hideKeyboard: () -> Unit) {
    var text by remember { mutableStateOf("") }
    val sendText = {
        if (text.isNotEmpty()) {
            val t = text.trim()
            if (t.startsWith("http://") || t.startsWith("https://")) {
                model.send(Action.OpenUrl(t))
            } else {
                model.send(Action.Text(text))
            }
            text = ""
        }
        hideKeyboard()
    }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        OutlinedTextField(
            value = text,
            onValueChange = { text = it },
            placeholder = { Text("Type, or paste a link") },
            singleLine = true,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
            keyboardActions = KeyboardActions(onSend = { sendText() }),
            modifier = Modifier.weight(1f),
        )
        FilledTonalButton(onClick = sendText, contentPadding = PaddingValues(8.dp)) { Text("Send") }
        FilledTonalButton(
            onClick = { model.send(Action.Keys("enter")) },
            contentPadding = PaddingValues(8.dp),
        ) { Text("Enter") }
        FilledTonalButton(
            onClick = { model.send(Action.Keys("backspace")) },
            contentPadding = PaddingValues(8.dp),
        ) { Text("⌫") }
    }
}

/**
 * Like a laptop touchpad: one finger moves the pointer, a tap clicks, a
 * two-finger tap right-clicks, and two fingers scroll.
 */
@Composable
private fun Touchpad(
    onMove: (Offset) -> Unit,
    onScroll: (Offset) -> Unit,
    onTap: () -> Unit,
    onTwoFingerTap: () -> Unit,
    onTouch: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val touch by rememberUpdatedState(onTouch)
    val move by rememberUpdatedState(onMove)
    val scroll by rememberUpdatedState(onScroll)
    val tap by rememberUpdatedState(onTap)
    val twoFingerTap by rememberUpdatedState(onTwoFingerTap)
    Box(
        modifier
            .clip(RoundedCornerShape(16.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant)
            .pointerInput(Unit) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    touch()
                    val start = down.uptimeMillis
                    var end = start
                    var fingers = 1
                    var travelled = 0f
                    var lastCentre: Offset? = null
                    while (true) {
                        val event = awaitPointerEvent()
                        val pressed = event.changes.filter { it.pressed }
                        end = event.changes.maxOf { it.uptimeMillis }
                        if (pressed.isEmpty()) break
                        fingers = max(fingers, pressed.size)
                        if (pressed.size >= 2) {
                            val centre = centre(pressed)
                            lastCentre?.let { last ->
                                val d = centre - last
                                travelled += d.getDistance()
                                // Natural scrolling: content follows the fingers.
                                scroll(-d / SCROLL_PIXELS)
                            }
                            lastCentre = centre
                        } else {
                            lastCentre = null
                            val change = pressed.first()
                            val d = change.position - change.previousPosition
                            if (fingers == 1) {
                                travelled += d.getDistance()
                                move(accelerate(d))
                            }
                        }
                        event.changes.forEach { it.consume() }
                    }
                    if (travelled < viewConfiguration.touchSlop && end - start < TAP_MILLIS) {
                        if (fingers >= 2) twoFingerTap() else tap()
                    }
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        Text(
            "Touchpad",
            color = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.5f),
        )
    }
}

private fun centre(changes: List<PointerInputChange>): Offset {
    var sum = Offset.Zero
    changes.forEach { sum += it.position }
    return sum / changes.size.toFloat()
}

/** Faster finger movement moves the pointer further, like a real touchpad. */
private fun accelerate(d: Offset): Offset {
    val speed = abs(d.x) + abs(d.y)
    val factor = min(1.0f + speed * 0.06f, 3.5f)
    return d * factor
}
