package dev.nimbus.media.tv.core

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ProviderProblemTest {
    @Test
    fun aBlockedAddressNamesWhatToAllow() {
        val p = Json.decodeFromString<ProviderProblem>("""{"code":"localNeedsApproval","message":"blocked","host":"192.168.1.5:7000"}""")
        assertEquals("192.168.1.5:7000", p.hostToAllow)
        assertTrue(p.explanation.contains("192.168.1.5:7000"))
    }

    @Test
    fun anyOtherProblemGivesItsReason() {
        val p = Json.decodeFromString<ProviderProblem>("""{"code":"notFound","message":"Its saved sign-in is missing","host":null}""")
        assertNull(p.hostToAllow)
        assertEquals("Couldn't load. Its saved sign-in is missing", p.explanation)
    }
}
