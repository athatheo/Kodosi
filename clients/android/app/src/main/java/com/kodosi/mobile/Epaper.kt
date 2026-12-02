package com.kodosi.mobile

import android.os.Build
import java.util.Locale
import org.lsposed.hiddenapibypass.HiddenApiBypass

enum class EpaperMaker(val title: String) {
    BOOX("BOOX"),
    BIGME("Bigme");

    companion object {
        val device: EpaperMaker? by lazy { of(Build.BRAND, Build.MANUFACTURER) }

        // Some BOOX models name their chip maker as the manufacturer, so the brand counts too. Neither Hisense, which
        // also sells LCD phones, nor the refresh rate, which e-paper reports like any phone, says e-paper.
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

fun Preferences.drawsForEpaper(device: EpaperMaker? = EpaperMaker.device): Boolean = when (epaper) {
    "on" -> true
    "off" -> false
    else -> device != null
}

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
