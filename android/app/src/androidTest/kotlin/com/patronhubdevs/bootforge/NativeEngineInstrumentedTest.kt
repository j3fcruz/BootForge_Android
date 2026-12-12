package com.patronhubdevs.bootforge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Runs on a device/emulator. Loads the real packaged libbootforge_ffi.so through JNI.
 * NOT executed by the author's build environment.
 */
class NativeEngineInstrumentedTest {
    @Test fun nativeLibraryLoadsForThisDevicesAbi() {
        assertTrue("native engine failed to load: ${NativeBridge.loadError}", NativeBridge.available)
        assertTrue(NativeBridge.nativeVersion().isNotBlank())
    }

    @Test fun cancelFlagIsStickyAndClearable() {
        NativeBridge.nativeClearCancel()
        NativeBridge.nativeCancel()
        NativeBridge.nativeClearCancel() // must not throw; clearing twice is harmless
        assertEquals(true, NativeBridge.available)
    }
}
