package com.patronhubdevs.bootforge

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import com.patronhubdevs.bootforge.ui.BootForgeApp
import com.patronhubdevs.bootforge.ui.BootForgeTheme

class MainActivity : ComponentActivity() {
    private val vm: MainViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Draw behind the system bars; the root layout applies safeDrawingPadding. Bar icon colours follow the system theme.
        enableEdgeToEdge()
        val granted = Build.VERSION.SDK_INT < 33 ||
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
        if (shouldAskNotificationPermission(Build.VERSION.SDK_INT, granted, restoredInstance = savedInstanceState != null)) {
            registerForActivityResult(androidx.activity.result.contract.ActivityResultContracts.RequestPermission()) {}
                .launch(Manifest.permission.POST_NOTIFICATIONS)
        }
        setContent { BootForgeTheme { BootForgeApp(vm) } }
    }

    override fun onResume() {
        super.onResume()
        vm.refreshDevices()
    }
}
