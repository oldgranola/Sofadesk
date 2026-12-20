package app.sofadesk

import android.app.Application
import android.content.Context
import android.net.Uri
import android.net.wifi.WifiManager
import android.widget.Toast
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import app.sofadesk.core.Button
import app.sofadesk.core.Device
import app.sofadesk.core.Remote
import app.sofadesk.core.SofaDesk
import app.sofadesk.core.buttons as defaultButtons
import app.sofadesk.core.PhoneEvent
import app.sofadesk.core.RemoteEvent
import app.sofadesk.core.SendProgress
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.isActive
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Another device asking to pair with this phone, waiting for an answer. */
data class PairQuestion(val requestId: ULong, val name: String, val code: String)

/** A file the PC wants to send, waiting for the person's answer. */
data class IncomingOffer(val transferId: ULong, val name: String, val size: ULong)

/** A file chosen on the Send tab; `size` is in bytes, null if unknown. */
data class PickedFile(val uri: Uri, val name: String, val size: Long?)

/**
 * Files on their way to the PC: file [index] of [count] is [name].
 * [waiting] means every byte of it is out and the PC is checking it.
 */
data class SendBatch(
    val index: Int,
    val count: Int,
    val name: String,
    val fileFraction: Float,
    val totalFraction: Float,
    val waiting: Boolean,
)

/** How a batch of files went: [arrived] of [count] arrived; [failed] says why the others did not. */
data class SendSummary(val pc: String, val arrived: Int, val failed: List<String>, val count: Int) {
    val ok: Boolean get() = failed.isEmpty()
    val headline: String
        get() = when {
            failed.isEmpty() && count == 1 -> "✓ 1 file arrived on $pc"
            failed.isEmpty() -> "✓ $count files arrived on $pc"
            arrived == 0 -> "Nothing arrived on $pc"
            else -> "$arrived of $count files arrived on $pc"
        }
}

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
 * Every call into Rust runs on [Core.thread], so input reaches the PC in
 * the order it was made and never blocks the screen.
 */
class SofaViewModel(app: Application) : AndroidViewModel(app) {
    private val rust = Core.thread
    private val prefs = Core.prefs(app)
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
    /** Good news for the person, such as "Paired with ...". */
    var info by mutableStateOf<String?>(null)
    /** Another device asking to pair, shown as a popup on any screen. */
    var pairQuestion by mutableStateOf<PairQuestion?>(null)
        private set
    private val questionQueue = ArrayDeque<PairQuestion>()
    /** Whether other devices can find this phone while the app is open. */
    var findable by mutableStateOf(false)
        private set
    /** The device being paired with is a phone (pairing only, no remote). */
    private var pairingPhone = false
    private var multicastLock: WifiManager.MulticastLock? = null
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
                    core = Core.get(app)
                }
            }
            started.onFailure {
                status = "Could not start: ${it.message}"
                return@launch
            }
            findable = withContext(rust) { core!!.isFindable() }
            if (findable) {
                // Android drops multicast (mDNS) packets unless an app holds this
                // lock; holding it while the app is open lets others find the phone.
                val wifi = app.applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
                multicastLock = wifi.createMulticastLock("sofadesk-findable").apply {
                    setReferenceCounted(false)
                    acquire()
                }
            }
            startPhoneEvents(core!!)
            devices = withContext(rust) { core!!.paired() }
            val last = Core.lastDevice(app)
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
                    status = "Nothing found. Check that SofaDesk is open on the other device " +
                        "and both are on the same Wi-Fi, or type its IP address."
                }
            } finally {
                lock.release()
                searching = false
            }
        }
    }

    /**
     * Connects to a device; asks to pair first if needed. If another PC is
     * connected, it is disconnected first.
     */
    fun connect(deviceId: String) {
        val core = core ?: return
        if (busy) return
        val isPhone = devices.firstOrNull { it.id == deviceId }?.isPhone == true
        status = null
        info = null
        if (isPhone && devices.any { it.id == deviceId && it.paired }) {
            info = "Already paired. The remote works with PCs; more phone-to-phone features come later."
            return
        }
        pairingPhone = isPhone
        busy = true
        listenJob?.cancel()
        offer = null
        offerQueue.clear()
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
            result.onFailure {
                status = "Could not connect: ${it.message}"
                // Any earlier connection was closed before trying.
                connectedId = null
                screen = Screen.Devices
            }
            val (name, paired, code) = result.getOrNull() ?: return@launch
            pcName = name
            if (!isPhone) Core.setLastDevice(getApplication(), deviceId)
            this@SofaViewModel.deviceId = deviceId
            connectedId = deviceId
            alwaysAccept = alwaysAccepts(deviceId)
            if (paired && isPhone) {
                disconnect()
                info = "Paired with $name."
            } else if (paired) {
                screen = Screen.Remote
                remote?.let { startListening(it) }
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
            // Cancelled meanwhile: the queued disconnect closes the connection.
            if (screen != Screen.Pairing || remote !== r) return@launch
            accepted.onFailure {
                status = "Pairing failed: ${it.message}"
                disconnect()
            }
            when (accepted.getOrNull()) {
                true -> if (pairingPhone) {
                    disconnect()
                    info = "Paired with $pcName."
                } else {
                    screen = Screen.Remote
                    startListening(r)
                }
                false -> {
                    status = "$pcName said no to pairing."
                    disconnect()
                }
                null -> {}
            }
        }
    }

    /** Listens for other devices asking to pair, while the app is open. */
    private fun startPhoneEvents(core: SofaDesk) {
        viewModelScope.launch(Dispatchers.IO) {
            while (isActive) {
                val event = runCatching { core.nextEvent(1000u) }.getOrNull() ?: continue
                withContext(Dispatchers.Main) { onPhoneEvent(event) }
            }
        }
    }

    private fun onPhoneEvent(event: PhoneEvent) {
        when (event) {
            is PhoneEvent.PairRequest -> {
                val q = PairQuestion(event.requestId, event.name, event.code)
                if (pairQuestion == null) pairQuestion = q else questionQueue.addLast(q)
            }
            is PhoneEvent.PairCancelled -> {
                questionQueue.removeAll { it.requestId == event.requestId }
                if (pairQuestion?.requestId == event.requestId) {
                    info = "${pairQuestion?.name} stopped asking to pair."
                    pairQuestion = questionQueue.removeFirstOrNull()
                }
            }
            is PhoneEvent.Paired -> {
                info = "Paired with ${event.name}."
                val core = core ?: return
                viewModelScope.launch {
                    val paired = withContext(rust) { core.paired() }
                    // Mark it paired in the list (or add it) without a new search.
                    val known = devices.map { d ->
                        paired.firstOrNull { it.id == d.id }?.let { d.copy(paired = true) } ?: d
                    }
                    devices = known + paired.filter { p -> known.none { it.id == p.id } }
                }
            }
        }
    }

    /** The person answered "Pair with ...?". */
    fun answerPairQuestion(accept: Boolean) {
        val q = pairQuestion ?: return
        pairQuestion = questionQueue.removeFirstOrNull()
        val core = core ?: return
        if (!accept) info = "Declined pairing with ${q.name}."
        viewModelScope.launch(rust) { runCatching { core.answerPairing(q.requestId, accept) } }
    }

    /** Disconnects from the PC and shows the device list. */
    fun disconnect() {
        screen = Screen.Devices
        listenJob?.cancel()
        offer = null
        offerQueue.clear()
        connectedId = null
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
            if (Core.lastDevice(getApplication()) == deviceId) {
                Core.setLastDevice(getApplication(), null)
            }
            devices = devices.map { if (it.id == deviceId) it.copy(paired = false) else it }
        }
    }

    /** Files chosen on the Send tab, waiting for the Send button. */
    val toSend = mutableStateListOf<PickedFile>()
    /** How far the files being sent have got, or null when nothing is sending. */
    var batch by mutableStateOf<SendBatch?>(null)
        private set
    var sending by mutableStateOf(false)
        private set
    /** How the last batch went, shown until the person closes it. */
    var summary by mutableStateOf<SendSummary?>(null)
        private set
    /** Results on the Send tab, newest last. */
    val sendLines = mutableStateListOf<ShareLine>()

    /** Adds files chosen in the picker to the list, skipping ones already there. */
    fun addFiles(uris: List<Uri>) {
        if (uris.isEmpty()) return
        val app = getApplication<Application>()
        viewModelScope.launch {
            val picked = withContext(Dispatchers.IO) {
                uris.filter { u -> toSend.none { it.uri == u } }
                    .map { u -> FileSending.describe(app, u).let { (name, size) -> PickedFile(u, name, size) } }
            }
            toSend += picked.filter { p -> toSend.none { it.uri == p.uri } }
            summary = null
        }
    }

    fun removeFile(file: PickedFile) {
        toSend.remove(file)
    }

    fun clearFiles() {
        toSend.clear()
    }

    fun dismissSummary() {
        summary = null
    }

    /** Sends the files in the list to the connected PC, one after another. */
    fun sendPicked() {
        val r = remote ?: return
        if (toSend.isEmpty() || sending) return
        val files = toSend.toList()
        sending = true
        summary = null
        val app = getApplication<Application>()
        val pc = pcName
        val totalBytes = files.sumOf { it.size ?: 0L }
        viewModelScope.launch {
            var doneBytes = 0L
            var arrived = 0
            val failed = mutableListOf<String>()
            try {
                files.forEachIndexed { i, picked ->
                    batch = SendBatch(i + 1, files.size, picked.name, 0f, FileSending.fraction(doneBytes, totalBytes), false)
                    val file = withContext(Dispatchers.IO) {
                        runCatching { FileSending.copyToScratch(app, picked.uri) }
                    }.getOrElse {
                        val line = ShareLine("Could not read ${picked.name}: ${it.message}", false)
                        sendLines += line
                        failed += line.text
                        null
                    }
                    if (file != null) {
                        val line = FileSending.send(r, file, pc) { sent, total ->
                            viewModelScope.launch {
                                if (!sending) return@launch
                                batch = SendBatch(
                                    index = i + 1,
                                    count = files.size,
                                    name = picked.name,
                                    fileFraction = FileSending.fraction(sent, total),
                                    totalFraction = FileSending.fraction(doneBytes + sent, totalBytes),
                                    waiting = sent >= total,
                                )
                            }
                        }
                        sendLines += line
                        if (line.ok == true) arrived++ else failed += line.text
                        withContext(Dispatchers.IO) { file.parentFile?.deleteRecursively() }
                    }
                    doneBytes += picked.size ?: 0L
                    toSend.remove(picked)
                }
            } finally {
                withContext(Dispatchers.IO) { FileSending.cleanUp(app) }
                batch = null
                sending = false
                val result = SendSummary(pc, arrived, failed.toList(), files.size)
                summary = result
                Toast.makeText(app, result.headline, Toast.LENGTH_LONG).show()
            }
        }
    }

    /** Sends text from the Send tab: a link opens on the PC, other text is saved there. */
    fun sendText(text: String) {
        val t = text.trim()
        if (t.isEmpty()) return
        if (t.startsWith("http://") || t.startsWith("https://")) {
            send(Action.OpenUrl(t))
            sendLines += ShareLine("Opened on $pcName: $t", true)
            return
        }
        val r = remote ?: return
        if (sending) return
        sending = true
        val app = getApplication<Application>()
        viewModelScope.launch {
            try {
                val file = withContext(Dispatchers.IO) { FileSending.textToScratch(app, t) }
                sendLines += FileSending.send(r, file, pcName) { _, _ -> }
            } finally {
                withContext(Dispatchers.IO) { FileSending.cleanUp(app) }
                sending = false
            }
        }
    }

    /** The file the PC wants to send, shown as an Accept / Decline popup. */
    var offer by mutableStateOf<IncomingOffer?>(null)
        private set
    private val offerQueue = ArrayDeque<IncomingOffer>()
    /** The file arriving from the PC and how far along (0 to 1). */
    var receiving by mutableStateOf<Pair<String, Float>?>(null)
        private set
    private var listenJob: Job? = null
    private var deviceId: String? = null
    /** The PC that is connected now, as its device ID, or null. */
    var connectedId by mutableStateOf<String?>(null)
        private set

    /** Listens for things the PC sends (files it offers) while connected. */
    private fun startListening(r: Remote) {
        listenJob?.cancel()
        listenJob = viewModelScope.launch(Dispatchers.IO) {
            while (isActive && remote === r) {
                val event = runCatching { r.nextEvent(1000u) }.getOrNull() ?: continue
                withContext(Dispatchers.Main) { onEvent(r, event) }
            }
        }
    }

    private fun onEvent(r: Remote, event: RemoteEvent) {
        when (event) {
            is RemoteEvent.FileOffered -> {
                val o = IncomingOffer(event.transferId, event.name, event.size)
                if (alwaysAccepts(deviceId)) {
                    receive(r, o)
                } else if (offer == null) {
                    offer = o
                } else {
                    offerQueue.addLast(o)
                }
            }
            is RemoteEvent.Disconnected -> {}
        }
    }

    private fun alwaysAccepts(id: String?): Boolean =
        id != null && prefs.getStringSet("always_accept", emptySet())!!.contains(id)

    /** The person answered the popup. */
    fun answerOffer(accept: Boolean, always: Boolean) {
        val o = offer ?: return
        offer = offerQueue.removeFirstOrNull()
        val r = remote ?: return
        if (accept && always) {
            deviceId?.let { id ->
                val set = prefs.getStringSet("always_accept", emptySet())!!.toMutableSet()
                set += id
                prefs.edit().putStringSet("always_accept", set).apply()
            }
            alwaysAccept = true
        }
        if (accept) {
            receive(r, o)
        } else {
            viewModelScope.launch(Dispatchers.IO) {
                runCatching { r.rejectFile(o.transferId, "declined on the phone") }
            }
            sendLines += ShareLine("Declined ${o.name} from $pcName.", null)
        }
    }

    private fun receive(r: Remote, o: IncomingOffer) {
        val app = getApplication<Application>()
        viewModelScope.launch {
            receiving = o.name to 0f
            val result = withContext(Dispatchers.IO) {
                runCatching {
                    val progress = object : SendProgress {
                        override fun progress(sent: ULong, total: ULong) {
                            val f = if (total == 0uL) 1f else sent.toFloat() / total.toFloat()
                            viewModelScope.launch { receiving = o.name to f }
                        }
                    }
                    val path = r.acceptFile(o.transferId, FileSending.incomingDir(app).absolutePath, progress)
                    FileSending.moveToDownloads(app, java.io.File(path))
                }
            }
            receiving = null
            sendLines += result.fold(
                { where -> ShareLine("Received ${o.name} from $pcName, saved in $where.", true) },
                { ShareLine("${o.name} was not received: ${it.message}", false) },
            )
        }
    }

    /** Stops always accepting files from the connected PC. */
    fun stopAlwaysAccepting() {
        val id = deviceId ?: return
        val set = prefs.getStringSet("always_accept", emptySet())!!.toMutableSet()
        set -= id
        prefs.edit().putStringSet("always_accept", set).apply()
        alwaysAccept = false
    }

    /** Whether files from the connected PC are accepted without asking. */
    var alwaysAccept by mutableStateOf(false)
        private set

    // Touchpad settings, kept on the phone.

    /** What a one-finger tap does: "left", "right" or "none". */
    var tapAction by mutableStateOf(prefs.getString("tap_action", "left") ?: "left")
        private set
    /** Off: content follows the fingers, like a phone. On: the other way round. */
    var reverseScroll by mutableStateOf(prefs.getBoolean("reverse_scroll", false))
        private set
    /** Scroll speed, 0.25 to 3 (1 = normal). */
    var scrollSpeed by mutableFloatStateOf(prefs.getFloat("scroll_speed", 1f))
        private set
    /** Pointer speed, 0.25 to 3 (1 = normal). */
    var pointerSpeed by mutableFloatStateOf(prefs.getFloat("pointer_speed", 1f))
        private set

    fun changeTapAction(value: String) {
        tapAction = value
        prefs.edit().putString("tap_action", value).apply()
    }

    fun changeReverseScroll(value: Boolean) {
        reverseScroll = value
        prefs.edit().putBoolean("reverse_scroll", value).apply()
    }

    fun changeScrollSpeed(value: Float) {
        scrollSpeed = value
        prefs.edit().putFloat("scroll_speed", value).apply()
    }

    fun changePointerSpeed(value: Float) {
        pointerSpeed = value
        prefs.edit().putFloat("pointer_speed", value).apply()
    }

    /** Puts every touchpad setting back to normal. */
    fun resetTouchpad() {
        changeTapAction("left")
        changeReverseScroll(false)
        changeScrollSpeed(1f)
        changePointerSpeed(1f)
    }

    /** The finger moved on the touchpad by [d] (already accelerated). */
    fun touchpadMove(d: Offset) {
        send(Action.Move(d.x * pointerSpeed, d.y * pointerSpeed))
    }

    /** Two fingers moved by [d] scroll steps, in finger direction. */
    fun touchpadScroll(d: Offset) {
        // Natural scrolling (content follows the fingers) unless reversed.
        val sign = if (reverseScroll) 1f else -1f
        send(Action.Scroll(d.x * scrollSpeed * sign, d.y * scrollSpeed * sign))
    }

    /** One-finger tap on the touchpad. */
    fun touchpadTap() {
        when (tapAction) {
            "left" -> send(Action.Click("left"))
            "right" -> send(Action.Click("right"))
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
        multicastLock?.let { runCatching { it.release() } }
        val r = remote
        remote = null
        // The core itself stays: it is shared by the whole app.
        Thread { r?.let { it.disconnect(); it.destroy() } }.start()
        super.onCleared()
    }
}
