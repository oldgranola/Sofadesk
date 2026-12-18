package app.sofadesk

import android.app.Activity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Tab
import androidx.compose.material3.TabRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp

/** Connected to a PC: tabs on one line at the top, then the connected PC's name. */
@Composable
fun ConnectedScreen(model: SofaViewModel) {
    var tab by rememberSaveable { mutableIntStateOf(0) }
    var settings by rememberSaveable { mutableStateOf(false) }
    val activity = LocalContext.current as? Activity
    // Back goes to the Remote tab, then puts the app in the background.
    // It never disconnects; use Disconnect on the Devices tab for that.
    BackHandler {
        if (tab != 0) tab = 0 else activity?.moveTaskToBack(true)
    }
    Column(Modifier.fillMaxSize()) {
        TabRow(selectedTabIndex = tab) {
            Tab(selected = tab == 0, onClick = { tab = 0 }, text = { Text("Remote") })
            Tab(selected = tab == 1, onClick = { tab = 1 }, text = { Text("Browser") })
            Tab(selected = tab == 2, onClick = { tab = 2 }, text = { Text("Send") })
            Tab(selected = tab == 3, onClick = { tab = 3 }, text = { Text("Devices") })
        }
        ConnectedLine(model.pcName, onSettings = { settings = true })
        model.receiving?.let { (name, fraction) ->
            Column(Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) {
                Text("Receiving $name")
                LinearProgressIndicator(progress = { fraction }, modifier = Modifier.fillMaxWidth())
            }
        }
        when (tab) {
            0 -> RemoteScreen(model)
            1 -> BrowserScreen(model)
            2 -> SendScreen(model)
            else -> DevicesTab(model)
        }
    }
    model.offer?.let { offer -> OfferDialog(model, offer) }
    if (settings) TouchpadSettingsDialog(model, onClose = { settings = false })
}

/**
 * A thin line under the tabs: a green dot and the connected PC's name,
 * and a gear button at the right for the touchpad settings.
 */
@Composable
private fun ConnectedLine(pcName: String, onSettings: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(8.dp).clip(CircleShape).background(Color(0xFF2E7D32)))
        Spacer(Modifier.size(8.dp))
        Text(
            pcName,
            style = MaterialTheme.typography.bodyMedium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        TextButton(
            onClick = onSettings,
            contentPadding = PaddingValues(horizontal = 8.dp, vertical = 0.dp),
            modifier = Modifier.height(32.dp),
        ) { Text("⚙ Touchpad") }
    }
}

/** Asks whether to accept a file the PC wants to send. */
@Composable
private fun OfferDialog(model: SofaViewModel, offer: IncomingOffer) {
    var always by remember(offer) { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = {},
        title = { Text("File from ${model.pcName}") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("${model.pcName} wants to send ${offer.name} (${humanSize(offer.size)}).")
                Text("It will be saved in Downloads/SofaDesk.")
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Checkbox(checked = always, onCheckedChange = { always = it })
                    Text("Always accept from this PC")
                }
            }
        },
        confirmButton = {
            TextButton(onClick = { model.answerOffer(accept = true, always = always) }) { Text("Accept") }
        },
        dismissButton = {
            TextButton(onClick = { model.answerOffer(accept = false, always = false) }) { Text("Decline") }
        },
    )
}

/** A size such as "3.2 MB". */
fun humanSize(bytes: ULong): String {
    val units = listOf("bytes", "KB", "MB", "GB", "TB")
    var value = bytes.toDouble()
    var unit = 0
    while (value >= 1000 && unit < units.size - 1) {
        value /= 1000
        unit++
    }
    return if (unit == 0) "$bytes bytes" else String.format(java.util.Locale.US, "%.1f %s", value, units[unit])
}

/** Send files, a link or a note to the PC. */
@Composable
private fun SendScreen(model: SofaViewModel) {
    val pickFiles = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        model.sendFiles(uris)
    }
    var text by remember { mutableStateOf("") }
    val focus = LocalFocusManager.current
    val sendText = {
        model.sendText(text)
        text = ""
        focus.clearFocus()
    }
    Column(
        Modifier.fillMaxSize().padding(16.dp).verticalScroll(rememberScrollState()),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text("Files are saved on the PC in Downloads/SofaDesk. Files the PC sends arrive in this phone's Downloads/SofaDesk.")
        Button(
            onClick = { pickFiles.launch(arrayOf("*/*")) },
            enabled = !model.sending,
            modifier = Modifier.fillMaxWidth(),
        ) { Text("Choose files to send") }

        Text("A link opens in the PC's browser; other text is saved as a note.")
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedTextField(
                value = text,
                onValueChange = { text = it },
                placeholder = { Text("Link or note") },
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                keyboardActions = KeyboardActions(onSend = { sendText() }),
                modifier = Modifier.weight(1f),
            )
            FilledTonalButton(onClick = sendText, enabled = !model.sending) { Text("Send") }
        }

        model.sendCurrent?.let { (name, fraction) ->
            Text("Sending $name")
            LinearProgressIndicator(progress = { fraction }, modifier = Modifier.fillMaxWidth())
        }
        model.sendLines.asReversed().forEach { line ->
            Text(
                line.text,
                color = if (line.ok == false) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
            )
        }
        if (model.alwaysAccept) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Files from this PC are accepted without asking.", Modifier.weight(1f))
                TextButton(onClick = { model.stopAlwaysAccepting() }) { Text("Ask again") }
            }
        }
        Text(
            "SofaDesk ${BuildConfig.VERSION_NAME}",
            style = MaterialTheme.typography.bodySmall,
        )
    }
}
