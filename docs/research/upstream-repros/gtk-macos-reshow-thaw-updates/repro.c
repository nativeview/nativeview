// GTK4 macOS backend: re-showing a hidden toplevel logs `gdk_surface_thaw_updates` CRITICAL.
#include <gtk/gtk.h>
static void pump(void){ while (g_main_context_iteration(NULL, FALSE)) {} }
int main(void){
  gtk_init();
  GtkWidget* w = gtk_window_new();
  gtk_window_set_decorated(GTK_WINDOW(w), FALSE);
  gtk_window_set_default_size(GTK_WINDOW(w), 200, 100);
  gtk_window_present(GTK_WINDOW(w)); pump();
  g_print("mapped=%d\n", gtk_widget_get_mapped(w));
  gtk_widget_set_visible(w, FALSE); pump();
  g_print("re-present\n");
  gtk_window_present(GTK_WINDOW(w)); pump();
  g_print("mapped=%d\n", gtk_widget_get_mapped(w));
  gtk_window_destroy(GTK_WINDOW(w)); pump();
  return 0;
}
