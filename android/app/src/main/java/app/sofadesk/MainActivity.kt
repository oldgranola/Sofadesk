package app.sofadesk

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.ui.Modifier

class MainActivity : ComponentActivity() {
    private val model: SofaViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            val colors = if (isSystemInDarkTheme()) darkColorScheme() else lightColorScheme()
            MaterialTheme(colorScheme = colors) {
                Surface(Modifier.fillMaxSize().safeDrawingPadding()) {
                    when (model.screen) {
                        Screen.Devices -> DevicesScreen(model)
                        Screen.Pairing -> {
                            BackHandler { model.showDevices() }
                            PairingScreen(model)
                        }
                        Screen.Remote -> {
                            BackHandler { model.showDevices() }
                            ConnectedScreen(model)
                        }
                    }
                    model.pairQuestion?.let { q ->
                        PairQuestionDialog(
                            q,
                            onAnswer = { model.answerPairQuestion(it) },
                        )
                    }
                }
            }
        }
    }
}
