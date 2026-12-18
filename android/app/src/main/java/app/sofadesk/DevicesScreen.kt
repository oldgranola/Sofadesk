package app.sofadesk

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import app.sofadesk.core.Device

/** The list of PCs and phones when nothing is connected: search, connect, pair, forget. */
@Composable
fun DevicesScreen(model: SofaViewModel) {
    Column(Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text("SofaDesk", style = MaterialTheme.typography.headlineMedium)
        Text("Pick a PC to control, or a device to pair with. It needs SofaDesk open and the same Wi-Fi.")
        if (model.findable) {
            Text(
                "While SofaDesk is open, other devices can find this phone and ask to pair.",
                style = MaterialTheme.typography.bodySmall,
            )
        }
        DeviceList(model, connectedId = null)
    }
}

/**
 * The Devices tab while connected. The connection stays open: the
 * connected PC is shown first with a Disconnect button, and tapping
 * another PC switches to it.
 */
@Composable
fun DevicesTab(model: SofaViewModel) {
    Column(Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Card(
            Modifier.fillMaxWidth(),
            colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.primaryContainer),
        ) {
            Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Connected", style = MaterialTheme.typography.bodySmall)
                    Text(model.pcName, style = MaterialTheme.typography.titleMedium)
                }
                OutlinedButton(onClick = { model.disconnect() }) { Text("Disconnect") }
            }
        }
        Text("Other devices: tap a PC to switch to it.")
        DeviceList(model, connectedId = model.connectedId)
    }
}

/** Search box, progress and the found or paired PCs, minus the connected one. */
@Composable
private fun ColumnScope.DeviceList(model: SofaViewModel, connectedId: String?) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        OutlinedTextField(
            value = model.manualAddress,
            onValueChange = { model.manualAddress = it },
            label = { Text("IP address (optional)") },
            singleLine = true,
            keyboardOptions = KeyboardOptions(
                keyboardType = KeyboardType.Uri,
                imeAction = ImeAction.Search,
            ),
            keyboardActions = KeyboardActions(onSearch = { model.search() }),
            modifier = Modifier.weight(1f),
        )
        Spacer(Modifier.size(8.dp))
        Button(onClick = { model.search() }, enabled = !model.searching) {
            Text("Search")
        }
    }

    if (model.searching || model.busy) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            CircularProgressIndicator(Modifier.size(20.dp))
            Spacer(Modifier.size(8.dp))
            Text(if (model.busy) "Connecting..." else "Searching...")
        }
    }
    model.status?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    model.info?.let { Text(it, color = MaterialTheme.colorScheme.primary) }

    LazyColumn(Modifier.weight(1f, fill = false), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        items(model.devices.filter { it.id != connectedId }, key = { it.id }) { device ->
            DeviceRow(
                device,
                enabled = !model.busy,
                onConnect = { model.connect(device.id) },
                onForget = { model.unpair(device.id) },
            )
        }
    }
    Spacer(Modifier.height(4.dp))
    Text(
        "SofaDesk ${BuildConfig.VERSION_NAME}",
        style = MaterialTheme.typography.bodySmall,
    )
}

@Composable
private fun DeviceRow(device: Device, enabled: Boolean, onConnect: () -> Unit, onForget: () -> Unit) {
    Card(
        Modifier.fillMaxWidth().clickable(enabled = enabled, onClick = onConnect),
    ) {
        Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(device.name, style = MaterialTheme.typography.titleMedium)
                val kind = if (device.isPhone) "Phone. " else ""
                val state = kind + when {
                    device.paired && device.seen -> "Paired, on the network"
                    device.paired -> "Paired (not seen in the last search)"
                    else -> "Not paired yet: tap to pair"
                }
                Text(state, style = MaterialTheme.typography.bodySmall)
                device.addresses.firstOrNull()?.let {
                    Text(it, style = MaterialTheme.typography.bodySmall)
                }
            }
            if (device.paired) {
                TextButton(onClick = onForget, enabled = enabled) { Text("Forget") }
            }
        }
    }
}
