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
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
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

/** Buttons on the Remote tab's middle row, in screen order. */
private val TOP_ROW = listOf("lens", "zoom-out", "zoom-in", "escape", "full-screen")
/** Buttons that live on the Remote tab rather than the Browser tab. */
val REMOTE_BUTTONS = TOP_ROW.toSet() + setOf("back", "forward")
/** Plain keys (label, keys) after the Browser tab's buttons, for menus such as Kodi's. */
private val BROWSER_KEYS = listOf("Backspace" to "backspace", "↑ Up" to "up")

/**
 * The remote: a big touchpad, then Lens, Z-, Z+, Esc, F11 and the keyboard
 * button, then Back, Left click, Right click and Forward. The keyboard
 * button opens a box that types each key straight into the PC.
 */
@Composable
fun RemoteScreen(model: SofaViewModel) {
    val byId = model.buttons.associateBy { it.id }
    var typing by rememberSaveable { mutableStateOf(false) }
    Column(Modifier.fillMaxSize().padding(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Touchpad(
            onMove = { model.touchpadMove(it) },
            onScroll = { model.touchpadScroll(it) },
            onTap = { model.touchpadTap() },
            onTwoFingerTap = { model.send(Action.Click("right")) },
            onTouch = {},
            modifier = Modifier.weight(1f).fillMaxWidth(),
        )

        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            TOP_ROW.mapNotNull { byId[it] }.forEach { button ->
                SmallButton(button.label, Modifier.weight(1f)) { model.send(Action.Button(button.id)) }
            }
            SmallButton("⌨", Modifier.weight(1f)) { typing = !typing }
        }

        Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
            byId["back"]?.let { b ->
                SmallButton(b.label, Modifier.weight(0.7f)) { model.send(Action.Button(b.id)) }
            }
            Button(
                onClick = { model.send(Action.Click("left")) },
                colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.primary),
                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                modifier = Modifier.weight(1f).height(44.dp),
            ) { Text("Left") }
            Button(
                onClick = { model.send(Action.Click("right")) },
                colors = ButtonDefaults.buttonColors(
                    containerColor = MaterialTheme.colorScheme.tertiary,
                    contentColor = MaterialTheme.colorScheme.onTertiary,
                ),
                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                modifier = Modifier.weight(1f).height(44.dp),
            ) { Text("Right") }
            byId["forward"]?.let { b ->
                SmallButton(b.label, Modifier.weight(0.7f)) { model.send(Action.Button(b.id)) }
            }
        }
        if (typing) LiveTypingRow(model, onDone = { typing = false })
        model.status?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    }
}

/**
 * The Browser tab: the browser buttons, Backspace and Up keys, a smaller
 * touchpad, and the text box with Send, Enter and Backspace.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun BrowserScreen(model: SofaViewModel) {
    val focus = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    // Drops the on-screen keyboard so the touchpad is fully visible again.
    val hideKeyboard = {
        keyboard?.hide()
        focus.clearFocus()
    }
    Column(Modifier.fillMaxSize().padding(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        FlowRow(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            model.buttons.filter { it.id !in REMOTE_BUTTONS }.forEach { button ->
                FilledTonalButton(
                    onClick = { model.send(Action.Button(button.id)) },
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                ) { Text(button.label) }
            }
            BROWSER_KEYS.forEach { (label, keys) ->
                FilledTonalButton(
                    onClick = { model.send(Action.Keys(keys)) },
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                ) { Text(label) }
            }
        }

        Touchpad(
            onMove = { model.touchpadMove(it) },
            onScroll = { model.touchpadScroll(it) },
            onTap = { model.touchpadTap() },
            onTwoFingerTap = { model.send(Action.Click("right")) },
            onTouch = hideKeyboard,
            modifier = Modifier.weight(1f).fillMaxWidth(),
        )

        TypingRow(model, hideKeyboard)
        model.status?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    }
}

/** A compact tonal button for the Remote tab's rows. */
@Composable
private fun SmallButton(label: String, modifier: Modifier, onClick: () -> Unit) {
    FilledTonalButton(
        onClick = onClick,
        contentPadding = PaddingValues(horizontal = 4.dp, vertical = 2.dp),
        modifier = modifier.height(40.dp),
    ) { Text(label, maxLines = 1) }
}

/**
 * A text box: on Send, a link opens in the PC's browser and any other text
 * is typed into whatever is selected on the PC. Enter and Backspace keys.
 */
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
            placeholder = { Text("Type text, or paste a link") },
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
                                // In finger direction; the settings decide which way it scrolls.
                                scroll(d / SCROLL_PIXELS)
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
