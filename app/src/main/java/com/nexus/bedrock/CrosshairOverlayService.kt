package com.nexus.bedrock

import android.app.Service
import android.content.Context
import android.content.Intent
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.PixelFormat
import android.os.IBinder
import android.provider.Settings
import android.view.Gravity
import android.view.View
import android.view.WindowManager

class CrosshairOverlayService : Service() {
    private var windowManager: WindowManager? = null
    private var overlayView: CrosshairOverlayView? = null

    override fun onCreate() {
        super.onCreate()
        if (!Settings.canDrawOverlays(this)) {
            stopSelf()
            return
        }
        windowManager = getSystemService(Context.WINDOW_SERVICE) as WindowManager
        overlayView = CrosshairOverlayView(this)
        val params = WindowManager.LayoutParams(
            WindowManager.LayoutParams.MATCH_PARENT,
            WindowManager.LayoutParams.MATCH_PARENT,
            WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE or
                WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or
                WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
                WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
            PixelFormat.TRANSLUCENT
        ).apply {
            gravity = Gravity.TOP or Gravity.START
            title = "NEXUS Crosshair"
        }
        try {
            windowManager?.addView(overlayView, params)
        } catch (_: Exception) {
            stopSelf()
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int =
        START_NOT_STICKY

    override fun onDestroy() {
        overlayView?.let { view ->
            try {
                windowManager?.removeView(view)
            } catch (_: Exception) {
                // The system may already have removed the overlay window.
            }
        }
        overlayView = null
        windowManager = null
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null
}

private class CrosshairOverlayView(context: Context) : View(context) {
    private val prefs = context.getSharedPreferences("nexus_settings", Context.MODE_PRIVATE)
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        strokeCap = Paint.Cap.ROUND
        style = Paint.Style.STROKE
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val style = prefs.getString("crosshair_style", "Classic") ?: "Classic"
        val sizeDp = prefs.getFloat("crosshair_size", 22f)
        val thicknessDp = prefs.getFloat("crosshair_thickness", 2f)
        val colors = intArrayOf(
            android.graphics.Color.rgb(155, 123, 255),
            android.graphics.Color.rgb(84, 214, 200),
            android.graphics.Color.rgb(255, 196, 107),
            android.graphics.Color.rgb(255, 107, 138),
            android.graphics.Color.WHITE
        )
        val colorIndex = prefs.getInt("crosshair_color", 0).coerceIn(colors.indices)
        paint.color = colors[colorIndex]
        paint.strokeWidth = thicknessDp * resources.displayMetrics.density
        val arm = sizeDp * resources.displayMetrics.density / 2f
        val cx = width / 2f
        val cy = height / 2f

        when (style) {
            "Dot" -> {
                paint.style = Paint.Style.FILL
                canvas.drawCircle(cx, cy, paint.strokeWidth * 1.5f, paint)
            }
            "Circle" -> {
                paint.style = Paint.Style.STROKE
                canvas.drawCircle(cx, cy, arm / 2f, paint)
            }
            "Cross" -> {
                paint.style = Paint.Style.STROKE
                canvas.drawLine(cx - arm, cy, cx + arm, cy, paint)
                canvas.drawLine(cx, cy - arm, cx, cy + arm, paint)
            }
            else -> {
                paint.style = Paint.Style.STROKE
                val gap = arm * 0.28f
                canvas.drawLine(cx - arm, cy, cx - gap, cy, paint)
                canvas.drawLine(cx + gap, cy, cx + arm, cy, paint)
                canvas.drawLine(cx, cy - arm, cx, cy - gap, paint)
                canvas.drawLine(cx, cy + gap, cx, cy + arm, paint)
            }
        }
    }
}
