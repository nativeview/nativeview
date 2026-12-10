package io.github.nativeview.widgets.demo;

import android.content.Context;
import io.github.nativeview.modules.widgets.NvAppWidgetProvider;

/** Concrete {@link NvAppWidgetProvider} receivers for the 3 NV demo widget kinds. */
public final class DemoWidgetProviders {
    public static final String KIND_TODOS = "todos";
    public static final String KIND_FOCUS = "focus";
    public static final String KIND_STATUS = "status";
    public static final String KIND_CELESTIAL = "celestial";

    private DemoWidgetProviders() {}

    public static final class TodosWidgetProvider extends NvAppWidgetProvider {
        @Override
        protected String widgetKind(Context context, int appWidgetId) {
            DemoWidgetsApplication.ensureNativeInitialized(context);
            return KIND_TODOS;
        }
    }

    public static final class FocusWidgetProvider extends NvAppWidgetProvider {
        @Override
        protected String widgetKind(Context context, int appWidgetId) {
            DemoWidgetsApplication.ensureNativeInitialized(context);
            return KIND_FOCUS;
        }
    }

    public static final class StatusWidgetProvider extends NvAppWidgetProvider {
        @Override
        protected String widgetKind(Context context, int appWidgetId) {
            DemoWidgetsApplication.ensureNativeInitialized(context);
            return KIND_STATUS;
        }
    }
}
