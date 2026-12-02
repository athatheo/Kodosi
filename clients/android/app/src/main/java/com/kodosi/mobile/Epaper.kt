package com.kodosi.mobile

import android.os.Build
import java.util.Locale
import org.lsposed.hiddenapibypass.HiddenApiBypass

/** Makers of e-paper devices that the app recognizes from the device's identity. */
enum class EpaperMaker(val title: String) {
    BOOX("BOOX"),
    BIGME("Bigme");

    companion object {
        /** The maker of this device's e-paper display, or null when the device is not known to have one. */
        val device: EpaperMaker? by lazy { of(Build.BRAND, Build.MANUFACTURER) }

        // Some BOOX models name their chip maker as the manufacturer, so the brand counts too. Hisense also sells
        // LCD phones under its brand, and e-paper panels report a refresh rate like any phone's, so neither one says
        // e-paper.
        fun of(brand: String?, manufacturer: String?): EpaperMaker? {
            val names = listOfNotNull(brand, manufacturer).map { it.lowercase(Locale.ROOT) }
            return when {
                names.any { it == "onyx" || it == "boox" } -> BOOX
                "bigme" in names -> BIGME
                else -> null
            }
        }
    }
}

/** Whether the app draws for an e-paper display: "automatic" does on a device known to have one. */
fun Preferences.drawsForEpaper(device: EpaperMaker? = EpaperMaker.device): Boolean = when (epaper) {
    "on" -> true
    "off" -> false
    else -> device != null
}

/**
 * Lets the app call BOOX's additions to Android, its screen updates and its handwriting mode, which Android hides from
 * apps as it hides its own internals. Only those are let through, and only on a BOOX. Returns whether this is a BOOX.
 */
fun reachOnyx(): Boolean = onyx

private val onyx: Boolean by lazy {
    if (EpaperMaker.device != EpaperMaker.BOOX) return@lazy false
    runCatching {
        HiddenApiBypass.addHiddenApiExemptions(
            "Landroid/onyx/",
            "Landroid/view/View;->refreshScreen",
            "Landroid/view/View;->setDefaultUpdateMode",
            "Landroid/view/View;->resetUpdateMode"
        )
    }
    true
}
