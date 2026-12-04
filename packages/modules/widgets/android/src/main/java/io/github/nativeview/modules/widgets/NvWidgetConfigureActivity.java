package io.github.nativeview.modules.widgets;

import android.app.Activity;
import android.appwidget.AppWidgetManager;
import android.content.Intent;
import android.os.Bundle;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.ListView;
import android.widget.SimpleAdapter;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * Zero-AndroidX {@link Activity} implementing {@code ACTION_APPWIDGET_CONFIGURE} for v1 single-entity
 * widget configuration.
 *
 * <p>Lists options from {@code listConfigOptions}, persists {@code appWidgetId -> configId} in
 * {@link NvWidgetConfigStore}, triggers an initial widget reload, and returns {@link #RESULT_OK}
 * with {@link AppWidgetManager#EXTRA_APPWIDGET_ID} (or {@link #RESULT_CANCELED} on back/cancel).
 */
public class NvWidgetConfigureActivity extends Activity {
    public static final String EXTRA_WIDGET_KIND = "io.github.nativeview.widgets.CONFIGURE_KIND";

    private int appWidgetId = AppWidgetManager.INVALID_APPWIDGET_ID;
    private String widgetKind = "default";
    private List<WidgetTypes.WidgetConfigOption> options = Collections.emptyList();
    private ListView listView;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        // Standard Android contract: default to CANCELED if user backs out before confirming.
        setResult(RESULT_CANCELED);

        final Intent intent = getIntent();
        if (intent != null) {
            appWidgetId = intent.getIntExtra(
                    AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID);
            final String extraKind = intent.getStringExtra(EXTRA_WIDGET_KIND);
            if (extraKind != null && !extraKind.isEmpty()) {
                widgetKind = extraKind;
            } else if (appWidgetId != AppWidgetManager.INVALID_APPWIDGET_ID) {
                widgetKind = NvWidgetConfigStore.loadWidgetKind(this, appWidgetId, "default");
            }
        }
        if (appWidgetId == AppWidgetManager.INVALID_APPWIDGET_ID) {
            finish();
            return;
        }

        options = loadConfigOptions(widgetKind, "");
        setContentView(buildContentView());
    }

    /** Returns the list of loaded configuration options shown by this activity. */
    public List<WidgetTypes.WidgetConfigOption> loadedOptions() {
        return options;
    }

    /** Selects {@code option}, persists {@code appWidgetId -> option.id}, triggers explicit update, and finishes with {@code RESULT_OK}. */
    public void selectOption(WidgetTypes.WidgetConfigOption option) {
        if (option == null || appWidgetId == AppWidgetManager.INVALID_APPWIDGET_ID) return;
        NvWidgetConfigStore.saveWidgetKind(this, appWidgetId, widgetKind);
        NvWidgetConfigStore.saveConfigId(this, appWidgetId, option.id);

        final NvWidgetsHost host = new NvWidgetsHost(this);
        final AppWidgetManager mgr = AppWidgetManager.getInstance(this);
        final android.appwidget.AppWidgetProviderInfo info =
                mgr != null ? mgr.getAppWidgetInfo(appWidgetId) : null;
        if (info != null && info.provider != null) {
            NvWidgetConfigStore.registerProvider(this, info.provider, widgetKind);
            host.reloadWidgetId(appWidgetId);
        } else {
            host.reloadTimelines(0L, widgetKind);
        }
        NvWidgetsHost.notifyWidgetsChanged();

        final Intent result = new Intent();
        result.putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, appWidgetId);
        setResult(RESULT_OK, result);
        finish();
    }

    /** Cancels configuration cleanly with {@code RESULT_CANCELED} and leaves stored config untouched. */
    public void cancelConfiguration() {
        final Intent result = new Intent();
        result.putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, appWidgetId);
        setResult(RESULT_CANCELED, result);
        finish();
    }

    /** Exposes the option {@link ListView} for UI inspection and Robolectric tests. */
    public ListView optionsListView() {
        return listView;
    }

    private List<WidgetTypes.WidgetConfigOption> loadConfigOptions(String kind, String query) {
        final NvWidgetsNativeBridge.Backend backend = NvWidgetsNativeBridge.backend();
        backend.configureContainer(NvWidgetsHost.resolveSharedContainerDir(this));
        final int[] status = new int[1];
        final byte[] encoded = backend.listConfigOptions(kind, query, status);
        if (status[0] != NvRuntimeAbi.STATUS_OK || encoded == null) {
            return Collections.emptyList();
        }
        return WidgetWireCodec.decodeConfigOptions(encoded);
    }

    private LinearLayout buildContentView() {
        final LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        final int pad = Math.round(16f * getResources().getDisplayMetrics().density);
        root.setPadding(pad, pad, pad, pad);

        listView = new ListView(this);
        final List<Map<String, String>> rows = new ArrayList<>(options.size());
        for (WidgetTypes.WidgetConfigOption opt : options) {
            final Map<String, String> row = new HashMap<>(2);
            row.put("title", opt.title);
            row.put("subtitle", opt.subtitle != null ? opt.subtitle : "");
            rows.add(row);
        }
        final SimpleAdapter adapter = new SimpleAdapter(
                this,
                rows,
                android.R.layout.simple_list_item_2,
                new String[] {"title", "subtitle"},
                new int[] {android.R.id.text1, android.R.id.text2});
        listView.setAdapter(adapter);
        listView.setOnItemClickListener((parent, view, position, id) -> {
            if (position >= 0 && position < options.size()) {
                selectOption(options.get(position));
            }
        });
        root.addView(listView, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        final Button cancelBtn = new Button(this);
        cancelBtn.setText(android.R.string.cancel);
        cancelBtn.setOnClickListener(v -> cancelConfiguration());
        root.addView(cancelBtn, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        return root;
    }
}
