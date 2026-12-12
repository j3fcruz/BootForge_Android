# Android USB access

* Uses `UsbManager` host mode; **no root**. Requires USB OTG hardware and an OTG cable/adapter.
* **Bulk-Only Transport only.** `UsbHost.classify` accepts interfaces with class 8 / subclass 6 / protocol 0x50.
  Protocol 0x62 (UAS) is detected and **rejected**; a device that offers a Bulk-Only alternate setting is switched
  to it, a UAS-only device is listed as unsupported with the reason. UAS is not implemented.
* USB permission is requested per device (immutable `PendingIntent`), the interface is claimed, and
  `setInterface` is called for a non-zero alternate setting.
* A USB attach/detach increments an epoch; any probe, selection or typed confirmation taken under an older epoch
  is discarded, and the confirmation screen re-probes the device. A replaced drive can therefore not inherit a
  confirmation.
* `BotUsbTransport` chunks transfers to 16 KiB per call and classifies results. Android's `bulkTransfer` returns
  only a negative number on failure, so **timeout vs. stall vs. disconnect is a heuristic** (a disconnect is
  decided from the device's connection state, a timeout from elapsed time); the code never claims more.
* Images come through the Storage Access Framework; the descriptor is detached and owned by Rust.
* Foreground service type `connectedDevice`: the service calls `startForeground` before doing any work, is
  `START_NOT_STICKY`, holds a partial wake lock and handles cancel even when no worker exists.
* If Android kills the process mid-write the record reads back as **INTERRUPTED**; the UI says the drive was
  partially overwritten and must not be used as boot media. Nothing is resumed automatically.
* Drives without a serial number are listed as ineligible with the reason.

## Verification status
Tested: BOT/SCSI engine against a mock target; chunking/classification and operation-state logic with JUnit on a
JVM; the JNI boundary under a JVM; the engine's raw-write and extraction paths through a mock BOT device.
**Not tested:** real devices, the Android SDK build, Compose UI, service lifecycle, foreground-service policy on
API 34+, OEM USB quirks, 16 KiB-page devices.
