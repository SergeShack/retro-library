package app.retrolibrary.companion

import android.animation.Animator
import android.animation.AnimatorListenerAdapter
import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.RadialGradient
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.animation.PathInterpolator
import android.widget.Button
import android.widget.FrameLayout

/** The desktop app's look (ui/style.css) for plain Android views. Keep the colours in step with it. */
object Ui {
    const val BG = 0xFF0B0D10.toInt()
    const val TEXT = 0xFFE7E4DA.toInt()
    const val LABEL = 0xFFC9CED4.toInt()
    const val HINT = 0xFFB9BFC6.toInt()
    const val LCD_TEXT = 0xFFF4E7C4.toInt()
    const val ACCENT = 0xFFFFB21E.toInt()
    const val OK = 0xFF5EE08A.toInt()
    const val ERR = 0xFFFF5A3C.toInt()

    fun title(c: Context): Typeface = c.resources.getFont(R.font.russo_one)
    fun body(c: Context): Typeface = c.resources.getFont(R.font.chakra_petch_medium)
    fun bold(c: Context): Typeface = c.resources.getFont(R.font.chakra_petch_semibold)

    fun vertical(top: Float, bottom: Float, colors: IntArray, stops: FloatArray? = null) =
        LinearGradient(0f, top, 0f, bottom, colors, stops, Shader.TileMode.CLAMP)

    val STEEL = intArrayOf(0xFF5D636B.toInt(), 0xFF474C54.toInt(), 0xFF3A3E45.toInt(), 0xFF30343A.toInt())
    val STEEL_STOPS = floatArrayOf(0f, .48f, .52f, 1f)

    /** Faint vertical scratches, tiled over the steel. */
    fun brush(): Shader = BitmapShader(
        Bitmap.createBitmap(intArrayOf(0x09FFFFFF, 0, 0, 0x0C000000), 4, 1, Bitmap.Config.ARGB_8888),
        Shader.TileMode.REPEAT, Shader.TileMode.REPEAT)

    fun rivet(canvas: Canvas, x: Float, y: Float, r: Float, paint: Paint) {
        paint.color = Color.BLACK // its alpha applies to the shader too
        paint.shader = RadialGradient(x - r * .3f, y - r * .3f, r * 1.3f,
            intArrayOf(0xFFDFE3E8.toInt(), 0xFF8A9099.toInt(), 0xFF2A2D31.toInt()),
            floatArrayOf(0f, .5f, 1f), Shader.TileMode.CLAMP)
        canvas.drawCircle(x, y, r, paint)
        paint.shader = null
    }
}

abstract class PlateDrawable(protected val d: Float) : Drawable() {
    protected val p = Paint(Paint.ANTI_ALIAS_FLAG)
    protected val r = RectF()
    override fun setAlpha(alpha: Int) {}
    override fun setColorFilter(cf: android.graphics.ColorFilter?) {}
    @Deprecated("Deprecated in Java")
    override fun getOpacity() = PixelFormat.TRANSLUCENT

    protected fun fill(c: Canvas, radius: Float, shader: Shader?, color: Int = Color.BLACK) {
        p.style = Paint.Style.FILL; p.color = color; p.shader = shader
        c.drawRoundRect(r, radius, radius, p)
        p.shader = null
    }

    protected fun stroke(c: Canvas, radius: Float, width: Float, color: Int) {
        p.style = Paint.Style.STROKE; p.strokeWidth = width; p.color = color
        c.drawRoundRect(r, radius, radius, p)
        p.style = Paint.Style.FILL
    }

    protected fun line(c: Canvas, y: Float, inset: Float, color: Int) {
        p.color = color
        c.drawRect(r.left + inset, y, r.right - inset, y + d, p)
    }
}

/** Brushed steel with a rivet in each corner. */
class SteelDrawable(density: Float, private val radius: Float) : PlateDrawable(density) {
    private val brush = Ui.brush()
    private var steel: Shader? = null

    override fun onBoundsChange(b: android.graphics.Rect) {
        steel = Ui.vertical(b.top.toFloat(), b.bottom.toFloat(), Ui.STEEL, Ui.STEEL_STOPS)
    }

    override fun draw(canvas: Canvas) {
        r.set(bounds)
        fill(canvas, radius, null)
        r.inset(d, d); r.bottom -= d
        fill(canvas, radius, steel)
        fill(canvas, radius, brush)
        line(canvas, r.top, radius, 0x30FFFFFF)
        line(canvas, r.bottom - d, radius, 0x80000000.toInt())
        val m = 9 * d
        for (x in floatArrayOf(r.left + m, r.right - m)) for (y in floatArrayOf(r.top + m, r.bottom - m))
            Ui.rivet(canvas, x, y, 3.2f * d, p)
    }
}

/** Recessed dark display: inputs, address, log. */
class LcdDrawable(density: Float) : PlateDrawable(density) {
    private var focused = false
    private var shade: Shader? = null

    override fun onBoundsChange(b: android.graphics.Rect) {
        shade = Ui.vertical(b.top.toFloat(), b.top + 6 * d, intArrayOf(0xCC000000.toInt(), 0))
    }
    override fun isStateful() = true
    override fun onStateChange(state: IntArray): Boolean {
        val f = android.R.attr.state_focused in state
        if (f == focused) return false
        focused = f; invalidateSelf(); return true
    }

    override fun draw(canvas: Canvas) {
        r.set(bounds)
        fill(canvas, 3 * d, null, 0x1CFFFFFF)
        r.bottom -= d
        fill(canvas, 3 * d, null, 0xFF0A0C0E.toInt())
        fill(canvas, 3 * d, shade)
        r.inset(d / 2, d / 2)
        stroke(canvas, 3 * d, d, if (focused) Ui.ACCENT else Color.BLACK)
        if (focused) { r.inset(d, d); stroke(canvas, 3 * d, d, 0x55FFB21E) }
    }
}

/** Bevelled button. The focus ring matters here: handhelds drive this screen with a D-pad. */
class KeyDrawable(density: Float, private val primary: Boolean) : PlateDrawable(density) {
    private var pressed = false
    private var focused = false
    private var face: Shader? = null

    override fun onBoundsChange(b: android.graphics.Rect) {
        val colors = if (primary) intArrayOf(0xFFFFD45C.toInt(), 0xFFF3A712.toInt(), 0xFFD88A00.toInt())
            else intArrayOf(0xFF737A83.toInt(), 0xFF4B5159.toInt(), 0xFF3D4249.toInt())
        face = Ui.vertical(b.top.toFloat(), b.bottom.toFloat(), colors, floatArrayOf(0f, .55f, 1f))
    }
    override fun isStateful() = true
    override fun onStateChange(state: IntArray): Boolean {
        val pr = android.R.attr.state_pressed in state
        val f = android.R.attr.state_focused in state
        if (pr == pressed && f == focused) return false
        pressed = pr; focused = f; invalidateSelf(); return true
    }

    override fun draw(canvas: Canvas) {
        val rad = 4 * d
        r.set(bounds); r.inset(2 * d, 2 * d)
        if (!pressed) { r.offset(0f, 2 * d); fill(canvas, rad, null, 0xFF0A0B0D.toInt()); r.offset(0f, -2 * d) }
        fill(canvas, rad, face)
        if (pressed) fill(canvas, rad, null, 0x30000000)
        else {
            line(canvas, r.top + d, rad, 0x45FFFFFF)
            line(canvas, r.bottom - 2 * d, rad, 0x40000000)
        }
        stroke(canvas, rad, d, if (primary) 0xFF3A2600.toInt() else 0xFF15171A.toInt())
        if (focused) { r.inset(-d, -d); stroke(canvas, rad, 2 * d, if (primary) Color.WHITE else Ui.ACCENT) }
    }
}

@SuppressLint("ViewConstructor")
class KeyButton(c: Context, label: String, primary: Boolean, onClick: () -> Unit) : Button(c) {
    private val d = resources.displayMetrics.density

    init {
        text = label
        typeface = Ui.bold(c)
        textSize = 15f
        isAllCaps = false
        stateListAnimator = null
        background = KeyDrawable(d, primary)
        setTextColor(if (primary) 0xFF1A1205.toInt() else 0xFFF1EFE8.toInt())
        if (!primary) setShadowLayer(1f, 0f, d, 0xAA000000.toInt())
        minHeight = (48 * d).toInt(); minimumHeight = minHeight
        minWidth = 0; minimumWidth = 0
        setPadding((16 * d).toInt(), 0, (16 * d).toInt(), 0)
        setOnClickListener { onClick() }
    }

    override fun drawableStateChanged() {
        super.drawableStateChanged()
        translationY = if (isPressed) 2 * resources.displayMetrics.density else 0f
    }
}

/** Row of LEDs as in the desktop progress panel: green while the server runs. */
class LedBar(c: Context) : View(c) {
    var on = false
        set(v) { if (field != v) { field = v; invalidate() } }
    private val d = resources.displayMetrics.density
    private val p = Paint(Paint.ANTI_ALIAS_FLAG)
    private val lcd = LcdDrawable(d)
    private var lit: Shader? = null

    override fun onMeasure(w: Int, h: Int) = setMeasuredDimension(MeasureSpec.getSize(w), (22 * d).toInt())
    override fun onSizeChanged(w: Int, h: Int, ow: Int, oh: Int) {
        lcd.setBounds(0, 0, w, h)
        lit = Ui.vertical(5 * d, h - 6 * d, intArrayOf(0xFFB8FFD0.toInt(), Ui.OK, 0xFF2A9C55.toInt()), floatArrayOf(0f, .6f, 1f))
    }

    override fun onDraw(canvas: Canvas) {
        lcd.draw(canvas)
        val n = 24
        val gap = 3 * d
        val cell = (width - 10 * d - gap * (n - 1)) / n
        p.color = 0xFF2A1D06.toInt()
        p.shader = if (on) lit else null
        for (i in 0 until n) {
            val x = 5 * d + i * (cell + gap)
            canvas.drawRoundRect(x, 5 * d, x + cell, height - 6 * d, d, d, p)
        }
    }
}

/** The steel doors that part when the app opens, as on the desktop. */
class BootDoors(c: Context) : FrameLayout(c) {
    private val left = Door(c, true)
    private val right = Door(c, false)

    init { addView(left); addView(right) }

    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        val w = r - l
        left.layout(0, 0, w / 2, b - t)
        right.layout(w / 2, 0, w, b - t)
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent) = true

    fun open() = post {
        for ((door, dir) in listOf(left to -1f, right to 1f)) {
            door.setLayerType(LAYER_TYPE_HARDWARE, null)
            door.animate().translationX(dir * (door.width + 1)).setStartDelay(250).setDuration(750)
                .setInterpolator(PathInterpolator(.45f, 0f, .2f, 1f))
                .setListener(if (door !== left) null else object : AnimatorListenerAdapter() {
                    override fun onAnimationEnd(animation: Animator) {
                        (parent as? ViewGroup)?.removeView(this@BootDoors)
                    }
                })
        }
    }

    private class Door(c: Context, private val isLeft: Boolean) : View(c) {
        private val d = resources.displayMetrics.density
        private val p = Paint(Paint.ANTI_ALIAS_FLAG)
        private val brush = Ui.brush()
        private var steel: Shader? = null
        private var plate: Shader? = null
        private val stripe = Path()
        private val word = if (isLeft) "RETRO" else "LIBRARY"
        private val font = Ui.title(c)

        override fun onSizeChanged(w: Int, h: Int, ow: Int, oh: Int) {
            steel = Ui.vertical(0f, h.toFloat(), intArrayOf(0xFF6A7078.toInt(), 0xFF454A51.toInt(),
                0xFF373B41.toInt(), 0xFF2A2D32.toInt()), floatArrayOf(0f, .45f, .55f, 1f))
            plate = Ui.vertical(h / 2 - 24 * d, h / 2 + 24 * d, intArrayOf(0xFF8A919A.toInt(), 0xFF5C626A.toInt()))
        }

        override fun onDraw(c: Canvas) {
            val w = width.toFloat(); val h = height.toFloat()
            p.shader = steel; c.drawRect(0f, 0f, w, h, p)
            p.shader = brush; c.drawRect(0f, 0f, w, h, p)
            p.shader = null
            var y = 46 * d
            while (y < h) {
                p.color = 0x55000000; c.drawRect(0f, y, w, y + 2 * d, p)
                p.color = 0x14FFFFFF; c.drawRect(0f, y + 2 * d, w, y + 3 * d, p)
                y += 48 * d
            }
            val rx = if (isLeft) 18 * d else w - 18 * d
            Ui.rivet(c, rx, 18 * d, 4 * d, p); Ui.rivet(c, rx, h - 18 * d, 4 * d, p)

            // Hazard strip along the meeting edge.
            val hw = 22 * d
            val x0 = if (isLeft) w - hw - 6 * d else 6 * d
            c.save(); c.clipRect(x0, 0f, x0 + hw, h)
            c.drawColor(0xFF16181B.toInt())
            p.color = 0xFFF2B01E.toInt()
            var s = -hw
            while (s < h + hw) {
                stripe.rewind()
                stripe.moveTo(x0, s + hw); stripe.lineTo(x0 + hw, s)
                stripe.lineTo(x0 + hw, s + 17 * d); stripe.lineTo(x0, s + hw + 17 * d); stripe.close()
                c.drawPath(stripe, p)
                s += 34 * d
            }
            c.restore()

            p.typeface = font; p.letterSpacing = .12f
            p.textSize = minOf(30 * d, w / 8)
            val tw = p.measureText(word); val ph = p.textSize * 1.6f; val pad = 14 * d
            val px = if (isLeft) x0 - 12 * d - tw - 2 * pad else x0 + hw + 12 * d
            p.shader = plate; c.drawRoundRect(px, h / 2 - ph / 2, px + tw + 2 * pad, h / 2 + ph / 2, 3 * d, 3 * d, p)
            p.shader = null
            p.style = Paint.Style.STROKE; p.strokeWidth = d; p.color = 0xFF111111.toInt()
            c.drawRoundRect(px, h / 2 - ph / 2, px + tw + 2 * pad, h / 2 + ph / 2, 3 * d, 3 * d, p)
            p.style = Paint.Style.FILL
            val base = h / 2 - (p.ascent() + p.descent()) / 2
            p.color = 0x50FFFFFF; c.drawText(word, px + pad, base + d, p)
            p.color = 0xFF2B2F35.toInt(); c.drawText(word, px + pad, base, p)
        }
    }
}
