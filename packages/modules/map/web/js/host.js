// Own parsed GeoJSON until the reactive source is replaced or unmounted.
const sources = new Map();
let sequence = 0;
export function publish(text) {
  let value;
  try { value = JSON.parse(text); } catch { return 0; }
  if (!value || typeof value !== "object" || !value.type) return 0;
  do { sequence = (sequence + 1) >>> 0; } while (!sequence || sources.has(sequence));
  sources.set(sequence, value);
  return sequence;
}
export function revoke(id) { sources.delete(id); }

// Each library shares one in-flight request across all maps. A failed
// download can be retried on the next mount or tile request.
function lazyScript(url, initialize) {
  let pending;
  return () => pending ??= new Promise((resolve, reject) => {
    const script = document.createElement("script");
    script.src = url;
    script.onload = () => {
      script.remove();
      try { resolve(initialize()); } catch (error) { reject(error); }
    };
    script.onerror = () => {
      script.remove();
      reject(Error("Map asset unavailable"));
    };
    document.head.append(script);
  }).catch(error => {
    pending = undefined;
    throw error;
  });
}

// The renderer lives in shadow DOM. Marker children stay in the application tree.
export function install(scriptUrl, readerUrl, decode, encode) {
  if (customElements.get("nv-map")) return;
  const reader = lazyScript(readerUrl, () => new globalThis.pmtiles.Protocol());
  const load = lazyScript(scriptUrl, () => {
    const sdk = globalThis.maplibregl;
    sdk.addProtocol("pmtiles", async (params, controller) => {
      const protocol = await reader();
      controller.signal.throwIfAborted();
      return protocol.tile(params, controller);
    });
    return sdk;
  });

  class Marker extends HTMLElement {
    set nvProps(bytes) {
      this.point = decode(bytes);
      this.hidden = !this.point;
      this.closest("nv-map")?.positionMarker(this);
    }
    connectedCallback() {
      this.setAttribute("role", "listitem");
      this.closest("nv-map")?.positionMarker(this);
    }
  }
  customElements.define("nv-map-marker", Marker);

  class MapElement extends HTMLElement {
    constructor() {
      super();
      this.attachShadow({mode:"open"}).innerHTML = `
        <style>
          :host{display:block;position:relative;overflow:hidden;isolation:isolate}
          #surface,#pins{position:absolute;inset:0}
          #pins{pointer-events:none;overflow:hidden}
          ::slotted(nv-map-marker){position:absolute!important;left:0!important;top:0!important;pointer-events:auto;color:CanvasText;background:Canvas;color-scheme:light dark;border-radius:4px}
          #credit{position:absolute;inset:auto 0 0 auto;background:#fffffff0;color:#171717;font:11px/1.35 system-ui;padding:2px 4px;overflow-wrap:anywhere}
          #credit a{color:inherit}
          slot[name=fallback]{position:absolute;inset:0;display:grid;place-items:center}
          :host([ready]) slot[name=fallback]{display:none}
        </style>
        <div id="surface"></div>
        <div id="pins" role="list"><slot></slot></div>
        <slot name="fallback"></slot>
        <div id="credit"><a href="https://openfreemap.org/">OpenFreeMap</a>
        <a href="https://openmaptiles.org/">© OpenMapTiles</a> Data from
        <a href="https://www.openstreetmap.org/copyright">OpenStreetMap</a></div>`;
      this.surface = this.shadowRoot.getElementById("surface");
      this.dark = matchMedia("(prefers-color-scheme: dark)");
      this.reduce = matchMedia("(prefers-reduced-motion: reduce)");
      this.theme = () => this.map?.setStyle(this.styleUrl(), {diff:false});
      this.resize = new ResizeObserver(() => this.map?.resize());
    }
    styleUrl() { return this.dark.matches ? this.props.darkStyle : this.props.lightStyle; }
    updateCredit() {
      const credit=this.shadowRoot.getElementById("credit");
      if (!this.defaultCredit) this.defaultCredit=credit.cloneNode(true);
      if (this.props.openFreeMap) credit.replaceChildren(...this.defaultCredit.cloneNode(true).childNodes);
      else if (this.props.versatiles) credit.replaceChildren("VersaTiles · ",this.defaultCredit.lastElementChild.cloneNode(true));
      else credit.textContent=this.props.credit;
    }
    set nvProps(bytes) {
      const props = decode(bytes);
      if (!props) return;
      const previous = this.props;
      this.props = props;
      this.updateCredit();
      if (!this.isConnected) return;
      if (!this.map) { this.start(); return; }
      if (previous.lightStyle !== props.lightStyle || previous.darkStyle !== props.darkStyle) this.theme();
      if (["centerLon","centerLat","zoom","pitchDeg","bearingDeg","left","top","right","bottom"].some(k => previous[k] !== props[k])) {
        this.map.easeTo({...this.camera(), duration:this.reduce.matches ? 0 : props.duration ?? 0});
      }
      if (previous.dataId !== props.dataId || previous.heat !== props.heat || previous.buildings !== props.buildings) this.layers();
    }
    camera() {
      const {centerLon,centerLat,zoom,bearingDeg,pitchDeg,left=0,right=0,top=0,bottom=0}=this.props;
      return {center:[centerLon,centerLat],zoom,bearing:bearingDeg,pitch:pitchDeg,padding:{left,right,top,bottom}};
    }
    connectedCallback() {
      this.slotFallback = () => {
        for (const child of this.children) {
          if (!(child instanceof Marker)) child.slot = "fallback";
        }
      };
      this.slotFallback();
      this.observer = new MutationObserver(this.slotFallback);
      this.observer.observe(this, {childList:true});
      if (this.props) this.start();
    }
    async start() {
      if (this.pending || this.map) return;
      const token = this.pending = {};
      try {
        const sdk = await load();
        if (token !== this.pending || !this.isConnected) return;
        if (!this.sheet) {
          this.sheet = document.createElement("style");
          this.sheet.textContent = sdk.nvStyle;
          this.shadowRoot.append(this.sheet);
        }
        const map = this.map = new sdk.Map({
          container:this.surface, style:this.styleUrl(), attributionControl:false,
          maxPitch:85, maxZoom:22, interactive:this.props.interactive !== false, ...this.camera()
        });
        map.jumpTo(this.camera());
        this.resize.observe(this);
        this.dark.addEventListener("change", this.theme);
        map.on("style.load", () => this.layers(true));
        map.on("render", () => this.positionMarkers());
        map.on("load", () => this.setAttribute("ready",""));
        map.on("movestart", e => { this.gesture = !!e.originalEvent; });
        map.on("dragstart", () => {this.gesture = true;});
        map.on("moveend", () => this.emit("moved"));
        map.on("idle", () => this.emit("idle"));
        map.on("click", e => { if (!this.held) this.emit("tap",e.lngLat); });
        const canvas = map.getCanvas();
        const cancel = () => clearTimeout(this.timer);
        canvas.addEventListener("pointerdown", e => {
          cancel();
          this.held = false;
          if (!e.isPrimary || e.button !== 0) return;
          const {x,y}=canvas.getBoundingClientRect();
          this.press=[e.clientX-x,e.clientY-y];
          this.pressClient=[e.clientX,e.clientY];
          this.timer=setTimeout(() => { this.held=true; this.emit("longpress",map.unproject(this.press)); },500);
        });
        canvas.addEventListener("pointermove", e => {
          if (this.pressClient && Math.hypot(e.clientX-this.pressClient[0], e.clientY-this.pressClient[1])>5) cancel();
        });
        for (const type of ["pointercancel","pointerup","pointerleave"]) canvas.addEventListener(type,cancel);
        map.on("movestart",cancel);
      } catch (error) {
        this.removeAttribute("ready");
        console.error(error);
      } finally {
        if (this.pending === token) this.pending = null;
      }
    }
    emit(name, point=this.map.getCenter()) {
      if (!this.map) return;
      const data = encode([point.lat,point.wrap().lng,this.map.getZoom(),this.map.getBearing(),this.map.getPitch(),Number(!!this.gesture)]);
      this.dispatchEvent(new CustomEvent("nv-native-component",{bubbles:true,detail:{name,data}}));
    }
    positionMarkers() {
      if (!this.map) return;
      for (const marker of this.children) this.positionMarker(marker);
    }
    positionMarker(marker) {
        if (!this.map || !(marker instanceof Marker) || !marker.point) return;
        const center=this.map.getCenter().lng;
        const {longitude,latitude}=marker.point;
        const lng=longitude+360*Math.round((center-longitude)/360);
        const point=this.map.project([lng,latitude]);
        marker.style.translate=`calc(${point.x}px - 50%) calc(${point.y}px - 100%)`;
    }
    layers(loaded=false) {
      const map=this.map;
      if (!map?.getStyle()?.layers) return;
      if (!loaded && !map.isStyleLoaded()) {
        map.once("idle", () => { if (this.map === map) this.layers(true); });
        return;
      }
      const {dataId,heat,buildings}=this.props;
      if (buildings && this.props.openMapTiles && map.getSource("openmaptiles") && !map.getLayer("building-3d")) {
        map.addLayer({
          id:"building-3d", type:"fill-extrusion", source:"openmaptiles", "source-layer":"building",
          minzoom:14, filter:["!",["has","hide_3d"]],
          paint:{"fill-extrusion-height":["get","render_height"],"fill-extrusion-base":["get","render_min_height"],
            "fill-extrusion-color":this.dark.matches?"#47505b":"#dedcd7","fill-extrusion-opacity":0.8}
        },map.getStyle().layers.find(layer=>layer.type==="symbol")?.id);
      }
      if (this.props.openMapTiles && map.getLayer("building-3d")) map.setLayoutProperty("building-3d","visibility",buildings?"visible":"none");
      const data=sources.get(dataId) ?? {type:"FeatureCollection",features:[]};
      if (!map.getSource("nv-data")) {
        if (!dataId) return;
        map.addSource("nv-data",{type:"geojson",data});
        for (const [type,geometry] of [["fill","Polygon"],["line","LineString"],["circle","Point"],["heatmap","Point"]]) {
          map.addLayer({id:"nv-"+type,type,source:"nv-data",filter:["==","$type",geometry]});
        }
      } else map.getSource("nv-data").setData(data);
      map.setLayoutProperty("nv-heatmap","visibility",heat?"visible":"none");
      map.setLayoutProperty("nv-circle","visibility",heat?"none":"visible");
    }
    disconnectedCallback() {
      clearTimeout(this.timer);
      this.pending=null;
      this.dark.removeEventListener("change",this.theme);
      this.resize.disconnect();
      this.observer.disconnect();
      const map=this.map;
      this.map=null;
      map?.remove();
      this.removeAttribute("ready");
    }
  }
  customElements.define("nv-map",MapElement);
}
