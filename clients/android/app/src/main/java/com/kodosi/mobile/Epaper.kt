package com.kodosi.mobile

import android.os.Build
import java.util.Locale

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
