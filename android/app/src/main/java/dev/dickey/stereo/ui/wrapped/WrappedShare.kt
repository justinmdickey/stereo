package dev.dickey.stereo.ui.wrapped

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import android.text.TextPaint
import androidx.core.content.FileProvider
import java.io.File

/**
 * The share image: 1080 x 1920 PNG drawn on the device from the card's [WText] (black, accent, big number).
 * It stays dark in every theme on purpose: it is a picture that leaves the app, and the dark card is its look.
 */
object WrappedShare {
    const val W = 1080
    const val H = 1920
    private val WHITE = Color.parseColor("#F2F2F2")
    private val GREY = Color.parseColor("#A6A6A6")

    fun render(t: WText, title: String): Bitmap {
        val gold = dev.dickey.stereo.ui.theme.AccentState.argb   // the accent the user picked, Gold by default
        val bmp = Bitmap.createBitmap(W, H, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        c.drawColor(Color.BLACK)
        fun paint(size: Float, color: Int, bold: Boolean = false) = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
            textSize = size; this.color = color; typeface = if (bold) Typeface.create(Typeface.DEFAULT, Typeface.BOLD) else Typeface.DEFAULT
        }
        fun fit(text: String, p: TextPaint, maxW: Float): String {
            if (p.measureText(text) <= maxW) return text
            var n = text.length
            while (n > 1 && p.measureText(text.take(n) + "...") > maxW) n--
            return text.take(n) + "..."
        }
        val left = 90f
        val maxW = W - 2 * left
        var y = 200f
        c.drawText(fit(title, paint(46f, gold, true), maxW), left, y, paint(46f, gold, true))
        y += 120f
        c.drawText(fit(t.kicker, paint(52f, GREY), maxW), left, y, paint(52f, GREY))
        y += 200f
        val bigText = t.bigNumber?.let { "%,d".format(java.util.Locale.US, it) } ?: t.big
        if (bigText != null) {
            var size = 220f
            var p = paint(size, WHITE, true)
            while (p.measureText(bigText) > maxW && size > 70f) { size -= 10f; p = paint(size, WHITE, true) }
            c.drawText(bigText, left, y, p)
            y += 90f
        }
        t.bigLabel?.let { c.drawText(fit(it, paint(56f, gold), maxW), left, y, paint(56f, gold)); y += 120f }
        y += 40f
        val pl = paint(54f, WHITE)
        val pr = paint(46f, GREY)
        for (line in t.lines.take(10)) {
            val right = line.right
            val rw = right?.let { pr.measureText(it) } ?: 0f
            c.drawText(fit(line.left, pl, maxW - rw - 30f), left, y, pl)
            if (right != null) c.drawText(right, W - left - rw, y, pr)
            y += 96f
        }
        t.footer?.let { c.drawText(fit(it, paint(44f, GREY), maxW), left, H - 240f, paint(44f, GREY)) }
        c.drawText("Stereo", left, H - 120f, paint(52f, gold, true))
        return bmp
    }

    /** Draws the image into cache/share/ and opens the system share sheet for it. */
    fun share(context: Context, t: WText, title: String) {
        val dir = File(context.cacheDir, "share").apply { mkdirs() }
        dir.listFiles()?.forEach { it.delete() }
        val file = File(dir, "stereo-wrapped.png")
        val bmp = render(t, title)
        file.outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
        bmp.recycle()
        val uri = FileProvider.getUriForFile(context, context.packageName + ".files", file)
        val send = Intent(Intent.ACTION_SEND).apply {
            type = "image/png"; putExtra(Intent.EXTRA_STREAM, uri); addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        context.startActivity(Intent.createChooser(send, "Share").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }
}
