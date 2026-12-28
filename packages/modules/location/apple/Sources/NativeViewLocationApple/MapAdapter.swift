#if canImport(MapKit) && !os(watchOS)
import Foundation
import MapKit
import NativeViewHost

@MainActor
public final class AppleMapViewAdapter {
    public static let componentName = "NvMapView"
    public init() {}

    public func createMapView(props: Data) -> MKMapView { let m = MKMapView(); updateMapView(m, props: props); return m }

    public func updateMapView(_ map: MKMapView, props: Data) {
        var r = BinReader(Array(props))
        guard let count = try? r.beginMap() else { return }
        var lat = 0.0, lon = 0.0, zoom = 2.0, style: Int64 = 0, user = false, compass = true, inter = true
        var pins: [MKPointAnnotation] = []
        for _ in 0..<count {
            guard let k = try? r.readMapKey() else { break }
            switch k {
            case "centerLat": lat = (try? r.readF64()) ?? lat
            case "centerLon": lon = (try? r.readF64()) ?? lon
            case "zoom": zoom = (try? r.readF64()) ?? zoom
            case "style": style = (try? r.readI64()) ?? style
            case "showsUserLocation": user = (try? r.readBool()) ?? user
            case "showsCompass": compass = (try? r.readBool()) ?? compass
            case "interactive": inter = (try? r.readBool()) ?? inter
            case "markers":
                for _ in 0..<((try? r.beginArray()) ?? 0) {
                    guard let mc = try? r.beginMap() else { break }
                    var mLat: Double?, mLon: Double?, title: String?, sub: String?
                    for _ in 0..<mc {
                        switch (try? r.readMapKey()) ?? "" {
                        case "latitude": mLat = try? r.readF64()
                        case "longitude": mLon = try? r.readF64()
                        case "title": title = try? r.readStr()
                        case "subtitle": sub = try? r.readStr()
                        default: try? r.skipValue()
                        }
                    }
                    if let mLat, let mLon {
                        let p = MKPointAnnotation(); p.coordinate = .init(latitude: mLat, longitude: mLon)
                        p.title = title; p.subtitle = sub; pins.append(p)
                    }
                }
            default: try? r.skipValue()
            }
        }
        let span = max(0.0005, min(180.0, 360.0 / pow(2.0, zoom)))
        map.setRegion(.init(center: .init(latitude: lat, longitude: lon), span: .init(latitudeDelta: span, longitudeDelta: span)), animated: false)
        map.mapType = [0: .standard, 1: .satellite, 2: .hybrid, 3: .mutedStandard][style] ?? .standard
        map.showsUserLocation = user; map.showsCompass = compass; map.isZoomEnabled = inter; map.isScrollEnabled = inter
        map.removeAnnotations(map.annotations.filter { !($0 is MKUserLocation) }); map.addAnnotations(pins)
    }
}
#endif
