package space.vortexmc.sweep.device

import androidx.core.view.WindowInsetsCompat
import androidx.core.view.ViewCompat
import androidx.core.graphics.Insets
import android.webkit.WebView
import android.view.View
import android.graphics.Color
import android.Manifest
import android.app.Activity
import android.app.AppOpsManager
import android.app.usage.StorageStatsManager
import android.os.Process
import android.os.storage.StorageManager
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.media.MediaMetadataRetriever
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.Settings
import android.util.Base64
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.concurrent.Executors

@InvokeArg
class PathsArgs {
    var paths: Array<String> = arrayOf()
}

@InvokeArg
class PathArgs {
    lateinit var path: String
}

private const val VIDSIZE = "com.vidsize.app"
// More addresses than this do not fit in one hand-over.
private const val MOST_SENT = 500
private const val THUMB_SIDE = 256
private const val ASK_NOTIFY = 4711

@TauriPlugin
class DevicePlugin(private val activity: Activity) : Plugin(activity) {
    // The app fits between the phone's bars. Drawn under them, the page could be
    // dragged by the height of a bar, with a side bar showing.
    private fun fitScreen(webView: WebView) {
        webView.overScrollMode = View.OVER_SCROLL_NEVER
        webView.isVerticalScrollBarEnabled = false
        webView.isHorizontalScrollBarEnabled = false
        webView.settings.setSupportZoom(false)
        val content = activity.findViewById<View>(android.R.id.content)
        content.setBackgroundColor(Color.parseColor("#190e15"))
        ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
            val types = WindowInsetsCompat.Type.systemBars() or
                WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime()
            val edge = insets.getInsets(types)
            view.setPadding(edge.left, edge.top, edge.right, edge.bottom)
            // Zeroed, not consumed: the page must not leave room for the bars again.
            WindowInsetsCompat.Builder(insets).setInsets(types, Insets.NONE).build()
        }
        content.requestApplyInsets()
    }

    override fun load(webView: WebView) {
        super.load(webView)
        activity.runOnUiThread { fitScreen(webView) }
    }

    // Commands arrive on the main thread; slow work leaves it.
    private val io = Executors.newSingleThreadExecutor()

    private val authority get() = "${activity.packageName}.sweep.fileprovider"

    @Command
    fun hasAccess(invoke: Invoke) {
        invoke.resolve(JSObject().put("granted", Environment.isExternalStorageManager()))
    }

    @Command
    fun requestAccess(invoke: Invoke) {
        try {
            try {
                activity.startActivity(
                    Intent(
                        Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                        Uri.parse("package:${activity.packageName}")
                    )
                )
            } catch (e: ActivityNotFoundException) {
                // Some phones only have the list of all apps.
                activity.startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
            }
            invoke.resolve()
        } catch (e: Exception) {
            invoke.reject(e.message ?: e.toString())
        }
    }

    @Command
    fun installedApps(invoke: Invoke) {
        background(invoke) {
            val apps = JSArray()
            @Suppress("DEPRECATION") // the typed form needs Android 13
            // Archived apps and ones removed with their data kept still own their files.
            activity.packageManager
                .getInstalledPackages(android.content.pm.PackageManager.MATCH_UNINSTALLED_PACKAGES)
                .forEach { apps.put(it.packageName) }
            JSObject().put("apps", apps)
        }
    }

    // Without "usage access" Android only tells an app its own size.
    private fun usageAllowed(): Boolean {
        val ops = activity.getSystemService(AppOpsManager::class.java)
        val mode = ops.unsafeCheckOpNoThrow(
            AppOpsManager.OPSTR_GET_USAGE_STATS, Process.myUid(), activity.packageName
        )
        return mode == AppOpsManager.MODE_ALLOWED || (mode == AppOpsManager.MODE_DEFAULT &&
            activity.checkSelfPermission(Manifest.permission.PACKAGE_USAGE_STATS) ==
            PackageManager.PERMISSION_GRANTED)
    }

    /** The size of each app with its data; no `apps` without usage access. */
    @Command
    fun appSizes(invoke: Invoke) {
        background(invoke) {
            val result = JSObject()
            if (usageAllowed()) result.put("apps", measureApps())
            result
        }
    }

    private fun measureApps(): JSArray {
        val stats = activity.getSystemService(StorageStatsManager::class.java)
        val packages = activity.packageManager
        val apps = JSArray()
        val counted = HashSet<Int>()
        @Suppress("DEPRECATION") // the typed form needs Android 13
        val installed = packages.getInstalledApplications(PackageManager.MATCH_UNINSTALLED_PACKAGES)
        for (info in installed) {
            // Lower ids are the system itself; packages sharing an id are measured together.
            if (info.uid % 100_000 < Process.FIRST_APPLICATION_UID || !counted.add(info.uid)) continue
            try {
                // Not queryStatsForUser: that one counts photos and videos too.
                val size = stats.queryStatsForUid(StorageManager.UUID_DEFAULT, info.uid)
                apps.put(
                    JSObject()
                        .put("name", packages.getApplicationLabel(info).toString())
                        .put("package", info.packageName)
                        .put("bytes", size.appBytes + size.dataBytes)
                )
            } catch (e: Exception) {
                // Gone since it was listed.
            }
        }
        return apps
    }

    /** Opens Android's usage access page. The answer comes from `appSizes` later. */
    @Command
    fun requestUsageAccess(invoke: Invoke) {
        try {
            try {
                activity.startActivity(
                    Intent(
                        Settings.ACTION_USAGE_ACCESS_SETTINGS,
                        Uri.parse("package:${activity.packageName}")
                    )
                )
            } catch (e: ActivityNotFoundException) {
                activity.startActivity(Intent(Settings.ACTION_USAGE_ACCESS_SETTINGS))
            }
            invoke.resolve()
        } catch (e: Exception) {
            invoke.reject(e.message ?: e.toString())
        }
    }

    /** Hands videos to VidSize, with leave to read them. */
    @Command
    fun sendVideos(invoke: Invoke) {
        val args = invoke.parseArgs(PathsArgs::class.java)
        background(invoke) {
            val uris = ArrayList<Uri>()
            for (path in args.paths.take(MOST_SENT)) {
                val file = File(path)
                if (file.isFile) uris.add(FileProvider.getUriForFile(activity, authority, file))
            }
            check(uris.isNotEmpty()) { "Those videos are not there any more." }
            val intent = Intent(
                if (uris.size == 1) Intent.ACTION_SEND else Intent.ACTION_SEND_MULTIPLE
            )
                .setPackage(VIDSIZE)
                .setType("video/*")
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
            if (uris.size == 1) intent.putExtra(Intent.EXTRA_STREAM, uris[0])
            else intent.putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
            // The read leave travels with the clip.
            val clip = ClipData.newRawUri("", uris[0])
            uris.drop(1).forEach { clip.addItem(ClipData.Item(it)) }
            intent.clipData = clip
            val result = JSObject()
            if (intent.resolveActivity(activity.packageManager) == null) {
                result.put("sent", 0).put("missing", true)
            } else {
                activity.startActivity(intent)
                result.put("sent", uris.size).put("missing", false)
            }
        }
    }

    /** A frame of a video as a small base64 JPEG; no `data` if there is none. */
    @Command
    fun videoFrame(invoke: Invoke) {
        val args = invoke.parseArgs(PathArgs::class.java)
        background(invoke) {
            val result = JSObject()
            frame(args.path)?.let { result.put("data", it) }
            result
        }
    }

    private fun frame(path: String): String? {
        val retriever = MediaMetadataRetriever()
        try {
            retriever.setDataSource(path)
            // A second in, to get past a black first frame; shorter videos give their nearest.
            val bitmap = retriever.getScaledFrameAtTime(
                1_000_000, MediaMetadataRetriever.OPTION_CLOSEST_SYNC, THUMB_SIDE, THUMB_SIDE
            ) ?: return null
            val out = ByteArrayOutputStream()
            bitmap.compress(Bitmap.CompressFormat.JPEG, 80, out)
            bitmap.recycle()
            return Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP)
        } finally {
            retriever.release()
        }
    }

    /** Schedules the low-space check, and asks once to be allowed to notify. */
    @Command
    fun watchSpace(invoke: Invoke) {
        try {
            SpaceWorker.schedule(activity.applicationContext)
            val prefs = SpaceWorker.prefs(activity)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                !prefs.getBoolean("asked", false) &&
                ContextCompat.checkSelfPermission(activity, Manifest.permission.POST_NOTIFICATIONS)
                != PackageManager.PERMISSION_GRANTED
            ) {
                prefs.edit().putBoolean("asked", true).apply()
                // The answer is not needed: the worker looks each time.
                ActivityCompat.requestPermissions(
                    activity, arrayOf(Manifest.permission.POST_NOTIFICATIONS), ASK_NOTIFY
                )
            }
            invoke.resolve()
        } catch (e: Exception) {
            invoke.reject(e.message ?: e.toString())
        }
    }

    @Command
    fun rescan(invoke: Invoke) {
        val args = invoke.parseArgs(PathsArgs::class.java)
        if (args.paths.isNotEmpty()) {
            MediaScannerConnection.scanFile(activity.applicationContext, args.paths, null, null)
        }
        invoke.resolve()
    }

    /** Hands a checked update to Android's installer, which asks the user. */
    @Command
    fun installApk(invoke: Invoke) {
        try {
            val file = File(invoke.parseArgs(PathArgs::class.java).path).canonicalFile
            require(file.path.startsWith(activity.cacheDir.canonicalPath + File.separator)) {
                "Not an update file"
            }
            val result = JSObject()
            if (!activity.packageManager.canRequestPackageInstalls()) {
                activity.startActivity(
                    Intent(
                        Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                        Uri.parse("package:${activity.packageName}")
                    )
                )
                result.put("started", false)
            } else {
                val uri = FileProvider.getUriForFile(activity, authority, file)
                activity.startActivity(
                    Intent(Intent.ACTION_VIEW)
                        .setDataAndType(uri, "application/vnd.android.package-archive")
                        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                )
                result.put("started", true)
            }
            invoke.resolve(result)
        } catch (e: Exception) {
            invoke.reject(e.message ?: e.toString())
        }
    }

    private fun background(invoke: Invoke, work: () -> JSObject) {
        io.execute {
            try {
                invoke.resolve(work())
            } catch (e: Exception) {
                invoke.reject(e.message ?: e.toString())
            }
        }
    }
}
