package cl.sospechoso.app

import android.content.res.Configuration
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.Drawable
import android.graphics.drawable.LayerDrawable
import android.os.Bundle
import android.view.Gravity
import android.view.View
import androidx.activity.enableEdgeToEdge
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  private var fondo: LayerDrawable? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    respetarBarras()
  }

  override fun onConfigurationChanged(newConfig: Configuration) {
    super.onConfigurationChanged(newConfig)
    // configChanges incluye uiMode: el modo oscuro llega aquí sin recrear la
    // actividad. Se repintan las franjas y los íconos de las barras.
    enableEdgeToEdge()
    pintarFondo()
  }

  /**
   * Edge-to-edge (obligatorio desde Android 15) dibuja la app debajo de la
   * barra de estado, la de navegación y el teclado. El WebView recién informa
   * esos márgenes a la web (env(safe-area-inset-*)) en versiones nuevas, así
   * que se resuelve aquí: el contenido se corre lo justo y las franjas que
   * quedan detrás de las barras se pintan con los colores de la cabecera y de
   * la barra de abajo de la web (values/colors.xml y values-night/colors.xml).
   */
  private fun respetarBarras() {
    val contenido = findViewById<View>(android.R.id.content)
    val capas = LayerDrawable(arrayOf<Drawable>(ColorDrawable(), ColorDrawable()))
    capas.setLayerGravity(1, Gravity.TOP or Gravity.FILL_HORIZONTAL)
    capas.setLayerHeight(1, 0)
    fondo = capas
    pintarFondo()
    contenido.background = capas
    ViewCompat.setOnApplyWindowInsetsListener(contenido) { vista, insets ->
      val barras = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
      val teclado = insets.getInsets(WindowInsetsCompat.Type.ime())
      vista.setPadding(barras.left, barras.top, barras.right, maxOf(barras.bottom, teclado.bottom))
      capas.setLayerHeight(1, barras.top)
      capas.invalidateSelf()
      // Ya aplicados: el WebView no los vuelve a sumar.
      WindowInsetsCompat.CONSUMED
    }
    ViewCompat.requestApplyInsets(contenido)
  }

  private fun pintarFondo() {
    val capas = fondo ?: return
    (capas.getDrawable(0) as ColorDrawable).color = ContextCompat.getColor(this, R.color.barra_abajo)
    (capas.getDrawable(1) as ColorDrawable).color = ContextCompat.getColor(this, R.color.barra_arriba)
    capas.invalidateSelf()
  }
}
