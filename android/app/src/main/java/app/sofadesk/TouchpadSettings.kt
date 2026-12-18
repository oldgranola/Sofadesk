package app.sofadesk

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import java.util.Locale

/** Touchpad settings: tap action, scroll direction, scroll and pointer speed. */
@Composable
fun TouchpadSettingsDialog(model: SofaViewModel, onClose: () -> Unit) {
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text("Touchpad settings") },
        text = {
            Column(
                Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text("One-finger tap", style = MaterialTheme.typography.titleSmall)
                listOf("left" to "Left click", "right" to "Right click", "none" to "Nothing").forEach { (value, label) ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        RadioButton(
                            selected = model.tapAction == value,
                            onClick = { model.changeTapAction(value) },
                        )
                        Text(label)
                    }
                }
                Text(
                    "A two-finger tap is always a right click; two fingers scroll.",
                    style = MaterialTheme.typography.bodySmall,
                )

                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("Reverse scroll direction", style = MaterialTheme.typography.titleSmall)
                        Text(
                            if (model.reverseScroll) {
                                "On: content moves against your fingers, like a mouse wheel."
                            } else {
                                "Off: content follows your fingers, like a phone."
                            },
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                    Switch(checked = model.reverseScroll, onCheckedChange = { model.changeReverseScroll(it) })
                }

                SpeedSlider("Scroll speed", model.scrollSpeed) { model.changeScrollSpeed(it) }
                SpeedSlider("Pointer speed", model.pointerSpeed) { model.changePointerSpeed(it) }
            }
        },
        confirmButton = { TextButton(onClick = onClose) { Text("Done") } },
        dismissButton = { TextButton(onClick = { model.resetTouchpad() }) { Text("Reset") } },
    )
}

/** A speed from 0.25x to 3x, with 1x as normal. */
@Composable
private fun SpeedSlider(label: String, value: Float, onChange: (Float) -> Unit) {
    Column {
        Text(
            "$label: ${String.format(Locale.US, "%.2gx", value)}",
            style = MaterialTheme.typography.titleSmall,
        )
        Slider(value = value, onValueChange = onChange, valueRange = 0.25f..3f, steps = 10)
    }
}
