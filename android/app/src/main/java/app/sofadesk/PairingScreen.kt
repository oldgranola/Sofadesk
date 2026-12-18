package app.sofadesk

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** Shows the 6-digit code while the PC's person decides. */
@Composable
fun PairingScreen(model: SofaViewModel) {
    Column(
        Modifier.fillMaxSize().padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(20.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text("Pair with ${model.pcName}", style = MaterialTheme.typography.headlineSmall)
        Text(
            model.pairingCode,
            fontSize = 48.sp,
            fontFamily = FontFamily.Monospace,
        )
        Text(
            "Check that ${model.pcName} shows the same code, then accept it there " +
                "(Accept in its SofaDesk window or app).",
            textAlign = TextAlign.Center,
        )
        CircularProgressIndicator()
        OutlinedButton(onClick = { model.showDevices() }) { Text("Cancel") }
    }
}
