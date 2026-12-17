package app.sofadesk

import android.content.Context
import android.content.SharedPreferences
import android.os.Build
import app.sofadesk.core.SofaDesk
import java.util.concurrent.Executors
import kotlinx.coroutines.asCoroutineDispatcher

/**
 * The one Rust core for the whole app, shared by the remote and the Share
 * screen. Every call into Rust runs on [thread], one background thread, so
 * input reaches the PC in order and never blocks the screen.
 */
object Core {
    val thread = Executors.newSingleThreadExecutor().asCoroutineDispatcher()

    @Volatile
    private var instance: SofaDesk? = null

    /** Starts the core the first time. Call from [thread]. */
    fun get(context: Context): SofaDesk =
        instance ?: synchronized(this) {
            instance ?: SofaDesk(
                context.applicationContext.filesDir.absolutePath,
                Build.MODEL ?: "Android phone",
            ).also { instance = it }
        }

    fun prefs(context: Context): SharedPreferences =
        context.applicationContext.getSharedPreferences("sofadesk", Context.MODE_PRIVATE)

    /** The PC used most recently, as its device ID. */
    fun lastDevice(context: Context): String? = prefs(context).getString("last_device", null)

    fun setLastDevice(context: Context, id: String?) {
        prefs(context).edit().apply {
            if (id == null) remove("last_device") else putString("last_device", id)
        }.apply()
    }
}
