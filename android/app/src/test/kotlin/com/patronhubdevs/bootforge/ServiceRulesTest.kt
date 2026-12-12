package com.patronhubdevs.bootforge

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ServiceRulesTest {
    @Test fun refusalNeverStopsTheServiceWhileAWriteIsRunning() {
        assertFalse(refusalMayStopService(writeInProgress = true))
    }

    @Test fun refusalStopsTheServiceWhenNothingIsRunning() {
        assertTrue(refusalMayStopService(writeInProgress = false))
    }

    @Test fun notificationPermissionAskedOnceOnFirstCreation() {
        assertTrue(shouldAskNotificationPermission(sdkInt = 34, granted = false, restoredInstance = false))
    }

    @Test fun notificationPermissionNotAskedAgainOnRecreation() {
        assertFalse(shouldAskNotificationPermission(sdkInt = 34, granted = false, restoredInstance = true))
    }

    @Test fun notificationPermissionNotAskedWhenGrantedOrNotApplicable() {
        assertFalse(shouldAskNotificationPermission(sdkInt = 34, granted = true, restoredInstance = false))
        assertFalse(shouldAskNotificationPermission(sdkInt = 31, granted = false, restoredInstance = false))
    }
}
