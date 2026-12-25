package space.vortexmc.sweep.device

import android.annotation.SuppressLint
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.SharedPreferences
import android.os.Environment
import android.os.StatFs
import android.text.format.Formatter
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.PeriodicWorkRequest
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import java.util.concurrent.TimeUnit

private const val CHANNEL = "low-space"
private const val NOTICE = 1

/**
 * About twice a day, warns once each time space runs low. It only warns: it
 * never touches a file.
 */
class SpaceWorker(context: Context, params: WorkerParameters) : Worker(context, params) {
    override fun doWork(): Result {
        val context = applicationContext
        val stat = StatFs(Environment.getExternalStorageDirectory().path)
        val free = stat.availableBytes
        // As in the app (`low` in session.rs): a tenth, or 10 GB on a large drive.
        val limit = minOf(stat.totalBytes / 10, 10_000_000_000L)
        val prefs = prefs(context)
        val notices = NotificationManagerCompat.from(context)
        if (free >= limit) {
            // Some room above the line ends the episode, so hovering on it warns once.
            if (free >= limit + limit / 10) {
                prefs.edit().putBoolean("warned", false).apply()
            }
            notices.cancel(NOTICE)
        } else if (!prefs.getBoolean("warned", false) && notify(context, notices, free)) {
            prefs.edit().putBoolean("warned", true).apply()
        }
        return Result.success()
    }

    /** False if it could not be shown, to try again next time. */
    @SuppressLint("MissingPermission") // areNotificationsEnabled covers it
    private fun notify(context: Context, notices: NotificationManagerCompat, free: Long): Boolean {
        if (!notices.areNotificationsEnabled()) return false
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL, "Low space", NotificationManager.IMPORTANCE_DEFAULT)
        )
        if (manager.getNotificationChannel(CHANNEL)?.importance == NotificationManager.IMPORTANCE_NONE) {
            return false
        }
        val notice = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.sweep_low_space)
            .setContentTitle("Storage is nearly full")
            .setContentText("${Formatter.formatFileSize(context, free)} free. Tap to see what can go.")
            .setAutoCancel(true)
        context.packageManager.getLaunchIntentForPackage(context.packageName)?.let {
            notice.setContentIntent(
                PendingIntent.getActivity(context, 0, it, PendingIntent.FLAG_IMMUTABLE)
            )
        }
        notices.notify(NOTICE, notice.build())
        return true
    }

    companion object {
        fun prefs(context: Context): SharedPreferences =
            context.getSharedPreferences("sweep-space", Context.MODE_PRIVATE)

        fun schedule(context: Context) {
            WorkManager.getInstance(context).enqueueUniquePeriodicWork(
                "low-space",
                ExistingPeriodicWorkPolicy.KEEP,
                PeriodicWorkRequest.Builder(SpaceWorker::class.java, 12, TimeUnit.HOURS).build()
            )
        }
    }
}
