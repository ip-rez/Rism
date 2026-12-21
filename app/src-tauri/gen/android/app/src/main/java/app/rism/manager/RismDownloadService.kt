package app.rism.manager

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import org.json.JSONObject

const val TAG_RISM = "Rism"
const val CHANNEL_ACTIVE = "rism_downloads_active"
const val CHANNEL_COMPLETE = "rism_downloads_complete"
const val NOTIF_ID_PROGRESS = 4201
const val NOTIF_ID_COMPLETE_BASE = 5000
const val ACTION_START = "app.rism.manager.action.START"
const val ACTION_UPDATE = "app.rism.manager.action.UPDATE"
const val ACTION_STOP = "app.rism.manager.action.STOP"
const val ACTION_COMPLETE = "app.rism.manager.action.COMPLETE"
const val ACTION_NOTIF_PAUSE = "app.rism.manager.action.NOTIF_PAUSE"
const val ACTION_NOTIF_CANCEL = "app.rism.manager.action.NOTIF_CANCEL"
const val EXTRA_PAYLOAD = "payload"
const val EXTRA_OPEN_PATH = "open_path"
const val EXTRA_ITEM_ID = "item_id"

fun ensureNotificationChannels(ctx: Context) {
  if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
  try {
    val nm = ctx.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager ?: return
    val active = NotificationChannel(
      CHANNEL_ACTIVE,
      "Active downloads",
      NotificationManager.IMPORTANCE_LOW
    ).apply {
      description = "Ongoing progress while Rism is downloading files"
      setShowBadge(false)
      enableVibration(false)
    }
    val complete = NotificationChannel(
      CHANNEL_COMPLETE,
      "Completed downloads",
      NotificationManager.IMPORTANCE_HIGH
    ).apply {
      description = "Alerts when downloads finish or need attention"
      setShowBadge(true)
    }
    nm.createNotificationChannel(active)
    nm.createNotificationChannel(complete)
  } catch (t: Throwable) {
    Log.e(TAG_RISM, "ensureNotificationChannels failed", t)
  }
}

fun canPostNotifications(ctx: Context): Boolean {
  return try {
    if (!NotificationManagerCompat.from(ctx).areNotificationsEnabled()) return false
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
      ContextCompat.checkSelfPermission(ctx, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
    } else {
      true
    }
  } catch (_: Throwable) {
    false
  }
}

/**
 * Posts a high-priority completion/failure notification directly via NotificationManager.
 * Never starts a Service, avoiding Android 8+ background IllegalStateException crashes.
 */
fun postCompletionNotification(ctx: Context, rawJson: String) {
  try {
    if (!canPostNotifications(ctx)) return
    ensureNotificationChannels(ctx)
    val json = try { JSONObject(rawJson) } catch (_: Throwable) { return }
    val fileName = json.optString("fileName", "Download complete")
    val sizeText = json.optString("size", "")
    val folder = json.optString("folder", "Download/Rism")
    val openPath = json.optString("path", "")
    val failed = json.optBoolean("failed", false)
    val notifId = NOTIF_ID_COMPLETE_BASE + (json.optString("id", fileName).hashCode() and 0x0FFF)

    val tapIntent = Intent(ctx, MainActivity::class.java).apply {
      flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
      putExtra(EXTRA_ITEM_ID, json.optString("id", ""))
      if (!failed && openPath.isNotEmpty()) {
        putExtra(EXTRA_OPEN_PATH, openPath)
      }
    }
    val pi = PendingIntent.getActivity(
      ctx,
      notifId,
      tapIntent,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
    )

    val title = if (failed) "Download failed" else "Download complete"
    val body = if (failed) {
      fileName
    } else {
      listOf(fileName, sizeText, folder).filter { it.isNotEmpty() }.joinToString(" · ")
    }

    val notif = NotificationCompat.Builder(ctx, CHANNEL_COMPLETE)
      .setSmallIcon(R.drawable.ic_stat_rism)
      .setColor(if (failed) 0xFFFF6B6B.toInt() else 0xFF3DD68C.toInt())
      .setContentTitle(title)
      .setContentText(body)
      .setStyle(NotificationCompat.BigTextStyle().bigText(body))
      .setAutoCancel(true)
      .setPriority(NotificationCompat.PRIORITY_HIGH)
      .setCategory(NotificationCompat.CATEGORY_STATUS)
      .setContentIntent(pi)
      .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
      .build()

    try {
      NotificationManagerCompat.from(ctx).notify(notifId, notif)
    } catch (_: SecurityException) {
    }
  } catch (t: Throwable) {
    Log.e(TAG_RISM, "postCompletionNotification failed", t)
  }
}

class DownloadActionReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    val action = intent.getStringExtra("action") ?: return
    val itemId = intent.getStringExtra("itemId") ?: return
    MainActivity.dispatchNotificationAction(action, itemId)
  }
}

/**
 * The ongoing progress notification. Shared by the service and [MainActivity.updateDownloadService]
 * so an update can refresh it in place without starting anything.
 */
fun buildProgressNotification(ctx: Context, rawJson: String): Notification {
  val json = try { JSONObject(rawJson) } catch (_: Throwable) { JSONObject() }
  val count = json.optInt("count", 1)
  val itemId = json.optString("id", "")
  val fileName = json.optString("fileName", "Downloading…")
  val pct = json.optInt("percent", -1)
  val speed = json.optString("speed", "")
  val eta = json.optString("eta", "")
  val status = json.optString("status", "Downloading")

  val title = if (count > 1) "Downloading $count files" else fileName
  val parts = mutableListOf<String>()
  if (count > 1) parts.add(fileName)
  if (pct in 0..100) parts.add("$pct%") else parts.add(status)
  if (speed.isNotEmpty()) parts.add(speed)
  if (eta.isNotEmpty()) parts.add("$eta left")
  val body = parts.joinToString(" · ")

  val open = Intent(ctx, MainActivity::class.java).apply {
    flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
  }
  val openPi = PendingIntent.getActivity(
    ctx,
    100,
    open,
    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
  )

  val builder = NotificationCompat.Builder(ctx, CHANNEL_ACTIVE)
    .setSmallIcon(R.drawable.ic_stat_rism)
    .setColor(0xFF7C6CFF.toInt())
    .setContentTitle(title)
    .setContentText(body)
    .setStyle(NotificationCompat.BigTextStyle().bigText(body))
    .setOngoing(true)
    .setOnlyAlertOnce(true)
    .setPriority(NotificationCompat.PRIORITY_LOW)
    .setCategory(NotificationCompat.CATEGORY_PROGRESS)
    .setContentIntent(openPi)
    .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)

  if (pct in 0..100) {
    builder.setProgress(100, pct, false)
  } else {
    builder.setProgress(0, 0, true)
  }

  if (itemId.isNotEmpty()) {
    val pauseIntent = Intent(ctx, DownloadActionReceiver::class.java).apply {
      action = ACTION_NOTIF_PAUSE
      putExtra("action", "pause")
      putExtra("itemId", itemId)
    }
    val pausePi = PendingIntent.getBroadcast(
      ctx,
      201,
      pauseIntent,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
    )
    builder.addAction(0, "Pause", pausePi)

    val cancelIntent = Intent(ctx, DownloadActionReceiver::class.java).apply {
      action = ACTION_NOTIF_CANCEL
      putExtra("action", "cancel")
      putExtra("itemId", itemId)
    }
    val cancelPi = PendingIntent.getBroadcast(
      ctx,
      202,
      cancelIntent,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
    )
    builder.addAction(0, "Cancel", cancelPi)
  }

  return builder.build()
}

class RismDownloadService : Service() {
  companion object {
    /** Whether this service is in the foreground state right now (startForeground succeeded). */
    @Volatile var isForeground: Boolean = false
      private set
  }

  private var wakeLock: PowerManager.WakeLock? = null
  private var lastUpdateMs: Long = 0L
  private var lastSignature: String = ""

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onCreate() {
    super.onCreate()
    ensureNotificationChannels(this)
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    try {
      when (intent?.action) {
        ACTION_STOP -> {
          releaseWakeLock()
          stopForegroundSafe()
          stopSelf()
          return START_NOT_STICKY
        }
        ACTION_COMPLETE -> {
          val raw = intent.getStringExtra(EXTRA_PAYLOAD)
          if (raw != null) postCompletionNotification(applicationContext, raw)
          return START_NOT_STICKY
        }
        ACTION_START, ACTION_UPDATE -> {
          val raw = intent.getStringExtra(EXTRA_PAYLOAD)
          if (raw != null) {
            val now = System.currentTimeMillis()
            val sig = raw.hashCode().toString()
            val isStart = intent.action == ACTION_START
            if (isStart || (now - lastUpdateMs >= 550L && sig != lastSignature) || now - lastUpdateMs >= 1200L) {
              lastUpdateMs = now
              lastSignature = sig
              val notif = buildProgressNotification(applicationContext, raw)
              // A start, or an update that finds the service not in the foreground state, must
              // promote it; only an already-foreground service may update the notification in place.
              if (isStart || !isForeground) {
                acquireWakeLock()
                startForegroundSafe(notif)
              } else {
                val nm = getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
                nm?.notify(NOTIF_ID_PROGRESS, notif)
              }
            }
          }
        }
      }
    } catch (t: Throwable) {
      Log.e(TAG_RISM, "RismDownloadService onStartCommand error", t)
    }
    return START_NOT_STICKY
  }

  override fun onDestroy() {
    releaseWakeLock()
    isForeground = false
    super.onDestroy()
  }

  private fun startForegroundSafe(notification: Notification) {
    try {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
        startForeground(NOTIF_ID_PROGRESS, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
      } else {
        startForeground(NOTIF_ID_PROGRESS, notification)
      }
      isForeground = true
    } catch (t: Throwable) {
      // Started through startForegroundService but could not go foreground (Android 12+ refuses a
      // background start). The system kills the process ~5 s later unless the service stops itself
      // ("did not then call Service.startForeground()"), and that kill cannot be caught in-app.
      isForeground = false
      releaseWakeLock()
      Log.w(TAG_RISM, "startForeground refused; stopping the service so the process survives", t)
      stopSelf()
    }
  }

  private fun stopForegroundSafe() {
    try {
      isForeground = false
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
        stopForeground(STOP_FOREGROUND_REMOVE)
      } else {
        @Suppress("DEPRECATION")
        stopForeground(true)
      }
    } catch (_: Throwable) {
    }
  }

  private fun acquireWakeLock() {
    try {
      if (wakeLock == null) {
        val pm = getSystemService(Context.POWER_SERVICE) as? PowerManager
        wakeLock = pm?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "Rism:DownloadWakeLock")?.apply {
          setReferenceCounted(false)
        }
      }
      if (wakeLock?.isHeld == false) {
        wakeLock?.acquire(30L * 60L * 1000L)
      }
    } catch (_: Throwable) {
    }
  }

  private fun releaseWakeLock() {
    try {
      if (wakeLock?.isHeld == true) wakeLock?.release()
    } catch (_: Throwable) {
    }
  }

}
