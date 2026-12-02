package dev.nve.widgets.demo;

import android.content.Context;
import dev.nve.modules.widgets.NveAppWidgetProvider;

/** Concrete {@link NveAppWidgetProvider} receivers for the 3 NVE demo widget kinds. */
public final class DemoWidgetProviders {
    public static final String KIND_TODOS = "todos";
    public static final String KIND_FOCUS = "focus";
    public static final String KIND_STATUS = "status";

    private DemoWidgetProviders() {}

    public static final class TodosWidgetProvider extends NveAppWidgetProvider {
        @Override
        protected String widgetKind(Context context, int appWidgetId) {
            DemoWidgetsApplication.ensureNativeInitialized(context);
            return KIND_TODOS;
        }
    }

    public static final class FocusWidgetProvider extends NveAppWidgetProvider {
        @Override
        protected String widgetKind(Context context, int appWidgetId) {
            DemoWidgetsApplication.ensureNativeInitialized(context);
            return KIND_FOCUS;
        }
    }

    public static final class StatusWidgetProvider extends NveAppWidgetProvider {
        @Override
        protected String widgetKind(Context context, int appWidgetId) {
            DemoWidgetsApplication.ensureNativeInitialized(context);
            return KIND_STATUS;
        }
    }
}
