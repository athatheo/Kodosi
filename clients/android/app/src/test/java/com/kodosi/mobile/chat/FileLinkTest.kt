package com.kodosi.mobile.chat

import org.junit.Assert.assertEquals
import org.junit.Test

class FileLinkTest {
    @Test
    fun aPathFromTheDriveOfAWindowsComputerLinksAsAFileAddress() {
        assertEquals("file:///C:/Users/ana/My%20Notes/plan.md", fileLink("C:\\Users\\ana\\My Notes\\plan.md"))
        assertEquals("file:///d:/work/plan.md", fileLink("d:/work/plan.md"))
    }
}
