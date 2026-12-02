package com.kodosi.mobile

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class EpaperTest {
    @Test
    fun ePaperDevicesAreKnownByTheirReportedIdentity() {
        assertEquals(EpaperMaker.BOOX, EpaperMaker.of("onyx", "onyx"))
        assertEquals(EpaperMaker.BOOX, EpaperMaker.of("onyx", "qualcomm"))
        assertEquals(EpaperMaker.BOOX, EpaperMaker.of(null, "ONYX"))
        assertEquals(EpaperMaker.BIGME, EpaperMaker.of("bigme", "bigme"))
    }

    @Test
    fun phonesAndTabletsStayOffUnlessThePersonTurnsItOn() {
        listOf("google" to "Google", "samsung" to "samsung", "TCL" to "TCL", "hisense" to "hisense").forEach {
            assertNull(EpaperMaker.of(it.first, it.second))
        }
        assertFalse(Preferences().drawsForEpaper(device = null))
        assertTrue(Preferences(epaper = "on").drawsForEpaper(device = null))
        assertTrue(Preferences().drawsForEpaper(device = EpaperMaker.BOOX))
        assertFalse(Preferences(epaper = "off").drawsForEpaper(device = EpaperMaker.BOOX))
    }
}
