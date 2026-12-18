package app.sofadesk

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp

/**
 * Always kept at the start of the box, so the phone keyboard has something
 * to delete and Backspace still reaches the PC when the box looks empty.
 */
private const val SENTINEL = " "
/** Above this length the box is cleared (between words) to keep it short. */
private const val MAX_BOX = 200

/** What to send to the PC so its text goes from [old] to [new]. */
internal data class TypingChange(val backspaces: Int, val typed: String)

/**
 * Compares the box before and after one keyboard change. Keyboards often
 * replace a whole word (suggestions, autocorrect), so this finds the part
 * both share and sends Backspace for the rest of [old], then the rest of [new].
 */
internal fun typingChange(old: String, new: String): TypingChange {
    var same = 0
    while (same < old.length && same < new.length && old[same] == new[same]) same++
    return TypingChange(old.length - same, new.substring(same))
}

/**
 * A box that sends every key straight to the PC: letters are typed into
 * whatever is selected there, Backspace deletes there, Enter presses Enter.
 * The phone keyboard opens as soon as it appears.
 */
@Composable
fun LiveTypingRow(model: SofaViewModel, onDone: () -> Unit) {
    var box by remember { mutableStateOf(TextFieldValue(SENTINEL, TextRange(SENTINEL.length))) }
    val focus = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    LaunchedEffect(Unit) {
        focus.requestFocus()
        keyboard?.show()
    }
    Row(
        Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        OutlinedTextField(
            value = box,
            onValueChange = { next ->
                val change = typingChange(box.text, next.text)
                repeat(change.backspaces) { model.send(Action.Keys("backspace")) }
                // Enter goes as the Enter key; the rest is typed as text.
                change.typed.split('\n').forEachIndexed { i, part ->
                    if (i > 0) model.send(Action.Keys("enter"))
                    if (part.isNotEmpty()) model.send(Action.Text(part))
                }
                val text = next.text.replace("\n", "")
                box = when {
                    // Deleted past the start: put the spare character back.
                    !text.startsWith(SENTINEL) -> TextFieldValue(SENTINEL, TextRange(SENTINEL.length))
                    // After Enter, or when long and not mid-word, start fresh.
                    text != next.text || (text.length > MAX_BOX && next.composition == null) ->
                        TextFieldValue(SENTINEL, TextRange(SENTINEL.length))
                    else -> next
                }
            },
            label = { Text("Typing on ${model.pcName}") },
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
            maxLines = 2,
            modifier = Modifier.weight(1f).focusRequester(focus),
        )
        FilledTonalButton(onClick = {
            keyboard?.hide()
            onDone()
        }) { Text("Done") }
    }
}
