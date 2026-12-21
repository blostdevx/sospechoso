package cl.sospechoso.app

import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.Context
import android.widget.RemoteViews

/** Widget de un toque: abre SOSpechoso directo en la hoja SOS. */
class WidgetSos : AppWidgetProvider() {
  override fun onUpdate(context: Context, appWidgetManager: AppWidgetManager, appWidgetIds: IntArray) {
    val vista = RemoteViews(context.packageName, R.layout.widget_sos)
    vista.setOnClickPendingIntent(R.id.widget_sos, Acciones.pendiente(context, "sos"))
    for (id in appWidgetIds) appWidgetManager.updateAppWidget(id, vista)
  }
}
