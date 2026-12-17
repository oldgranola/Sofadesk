package app.sofadesk

import android.app.Application
import android.content.Context
import android.net.wifi.WifiManager
import android.os.Build
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import app.sofadesk.core.Button
import app.sofadesk.core.Device
import app.sofadesk.core.Remote
import app.sofadesk.core.SofaDesk
import app.sofadesk.core.buttons as defaultButtons
import java.util.concurrent.Executors
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Which screen is showing. */
enum class Screen { Devices, Pairing, Remote }

/** Something to send to the PC, in order. */
sealed interface Action {
    data class Move(val dx: Float, val dy: Float) : Action
    data class Scroll(val dx: Float, val dy: Float) : Action
    data class Click(val button: String, val double: Boolean = false) : Action
    data class Button(val id: String) : Action
    data class Keys(val keys: String) : Action
    data class Text(val text: String) : Action
    data class OpenUrl(val url: String) : Action
}

/**
 * Holds the connection to the Rust core and the app's state.
 *
 * Every call into Rust runs on one background thread ([rust]), so input
 * reaches the PC in the order it was made and never blocks the screen.
 */
class SofaViewModel(app: Application) : AndroidViewModel(app) {
    private val rust = Executors.newSingleThreadExecutor().asCoroutineDispatcher()
    private val prefs = app.getSharedPreferences("sofadesk", Context.MODE_PRIVATE)
    @Volatile private var core: SofaDesk? = null
    @Volatile private var remote: Remote? = null
    private val actions = Channel<Action>(Channel.UNLIMITED)

    var screen by mutableStateOf(Screen.Devices)
        private set
    var devices by mutableStateOf<List<Device>>(emptyList())
        private set
    var searching by mutableStateOf(false)
        private set
    var busy by mutableStateOf(false)
        private set
    /** A message for the person, such as an error. */
    var status by mutableStateOf<String?>(null)
    var pcName by mutableStateOf("")
        private set
    var pairingCode by mutableStateOf("")
        private set
    var manualAddress by mutableStateOf(prefs.getString("manual_address", "") ?: "")

    val buttons: List<Button> = defaultButtons()

    init {
        viewModelScope.launch {
            val started = withContext(rust) {
                runCatching {
                    core = SofaDesk(app.filesDir.absolutePath, Build.MODEL ?: "Android phone")
                }
            }
            started.onFailure {
                status = "Could not start: ${it.message}"
                return@launch
            }
            devices = withContext(rust) { core!!.paired() }
            val last = prefs.getString("last_device", null)
            if (last != null && devices.any { it.id == last }) connect(last) else search()
        }
        viewModelScope.launch { sendLoop() }
    }

    /** Looks for PCs for a few seconds. */
    fun search() {
        val core = core ?: return
        if (searching) return
        searching = true
        status = null
        prefs.edit().putString("manual_address", manualAddress.trim()).apply()
        viewModelScope.launch {
            val extra = listOf(manualAddress.trim()).filter { it.isNotEmpty() }
            val wifi = getApplication<Application>().applicationContext
                .getSystemService(Context.WIFI_SERVICE) as WifiManager
            // Android drops multicast (mDNS) packets unless an app holds this lock.
            val lock = wifi.createMulticastLock("sofadesk-search").apply {
                setReferenceCounted(false)
                acquire()
            }
            try {
                devices = withContext(rust) { core.search(3u, extra) }
                if (devices.isEmpty()) {
                    status = "No PCs found. Check that sofadeskd is running on the PC and " +
                        "both are on the same Wi-Fi, or type the PC's IP address."
                }
            } finally {
                lock.release()
                searching = false
            }
        }
    }

    /** Connects to a device; asks to pair first if needed. */
    fun connect(deviceId: String) {
        val core = core ?: return
        busy = true
        status = null
        viewModelScope.launch {
            val result = withContext(rust) {
                runCatching {
                    remote?.let { it.disconnect(); it.destroy() }
                    remote = null
                    val r = core.connect(deviceId)
                    remote = r
                    Triple(r.name(), r.isPaired(), r.pairingCode())
                }
            }
            busy = false
            result.onFailure { status = "Could not connect: ${it.message}" }
            val (name, paired, code) = result.getOrNull() ?: return@launch
            pcName = name
            prefs.edit().putString("last_device", deviceId).apply()
            if (paired) {
                screen = Screen.Remote
            } else {
                pairingCode = code
                screen = Screen.Pairing
                pair()
            }
        }
    }

    private fun pair() {
        val r = remote ?: return
        viewModelScope.launch {
            val accepted = withContext(rust) { runCatching { r.requestPairing(120u) } }
            accepted.onFailure {
                status = "Pairing failed: ${it.message}"
                screen = Screen.Devices
            }
            when (accepted.getOrNull()) {
                true -> screen = Screen.Remote
                false -> {
                    status = "The PC said no to pairing."
                    screen = Screen.Devices
                }
                null -> {}
            }
        }
    }

    /** Leaves the remote screen and shows the device list. */
    fun showDevices() {
        screen = Screen.Devices
        viewModelScope.launch {
            devices = withContext(rust) {
                remote?.let { it.disconnect(); it.destroy() }
                remote = null
                core?.paired() ?: emptyList()
            }
        }
    }

    /** Forgets a paired PC. */
    fun unpair(deviceId: String) {
        val core = core ?: return
        viewModelScope.launch {
            withContext(rust) { runCatching { core.unpair(deviceId) } }
            if (prefs.getString("last_device", null) == deviceId) {
                prefs.edit().remove("last_device").apply()
            }
            devices = devices.map { if (it.id == deviceId) it.copy(paired = false) else it }
        }
    }

    /** Queues input for the PC. */
    fun send(action: Action) {
        actions.trySend(action)
    }

    private suspend fun sendLoop() {
        while (true) {
            var action = actions.receive()
            // Pointer moves pile up while sending; merge them into one.
            if (action is Action.Move) {
                var dx = action.dx
                var dy = action.dy
                while (true) {
                    val next = actions.tryReceive().getOrNull() ?: break
                    if (next is Action.Move) {
                        dx += next.dx
                        dy += next.dy
                    } else {
                        deliver(Action.Move(dx, dy))
                        action = next
                        dx = 0f
                        dy = 0f
                        break
                    }
                }
                if (action is Action.Move) action = Action.Move(dx, dy)
            }
            deliver(action)
        }
    }

    private suspend fun deliver(action: Action) {
        val r = remote ?: return
        val result = withContext(rust) {
            runCatching {
                when (action) {
                    is Action.Move -> if (action.dx != 0f || action.dy != 0f) {
                        r.movePointer(action.dx, action.dy)
                    }
                    is Action.Scroll -> r.scroll(action.dx, action.dy)
                    is Action.Click -> r.click(action.button, action.double)
                    is Action.Button -> r.pressButton(action.id)
                    is Action.Keys -> r.pressKeys(action.keys)
                    is Action.Text -> r.typeText(action.text)
                    is Action.OpenUrl -> r.openUrl(action.url)
                }
            }
        }
        status = result.exceptionOrNull()?.let { "Not sent: ${it.message}" }
    }

    override fun onCleared() {
        val r = remote
        remote = null
        val c = core
        core = null
        Thread {
            r?.let { it.disconnect(); it.destroy() }
            c?.destroy()
        }.start()
        super.onCleared()
    }
}
