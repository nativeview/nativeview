import NativeViewMediaFit
import SwiftUI

public struct StageView: View {
    @ObservedObject public var model: ShowcaseModel

    public init(model: ShowcaseModel) {
        self.model = model
    }

    public var body: some View {
        let rep = model.report
        let box = model.container.size
        VStack(alignment: .leading, spacing: 14) {
            Text("NativeView Media Fit — Apple Swift Showcase")
                .font(.title2.bold())

            HStack(spacing: 8) {
                ForEach(NvImageFit.allCases, id: \.rawValue) { f in
                    Button(ShowcaseModel.fitLabel(f)) { model.fit = f }
                        .buttonStyle(.borderedProminent)
                        .tint(model.fit == f ? .accentColor : .gray)
                }
            }

            HStack(spacing: 8) {
                ForEach(NvImageSampling.allCases, id: \.rawValue) { s in
                    Button(ShowcaseModel.samplingLabel(s)) { model.sampling = s }
                        .buttonStyle(.borderedProminent)
                        .tint(model.sampling == s ? .accentColor : .gray)
                }
                Spacer()
                ForEach(SourcePreset.allCases) { src in
                    Button(src.title) { model.source = src }
                        .buttonStyle(.borderedProminent)
                        .tint(model.source == src ? .accentColor : .gray)
                }
            }

            HStack(spacing: 8) {
                ForEach(ContainerPreset.allCases) { boxPreset in
                    Button(boxPreset.title) { model.container = boxPreset }
                        .buttonStyle(.borderedProminent)
                        .tint(model.container == boxPreset ? .accentColor : .gray)
                }
                Spacer()
                ForEach([UInt32(0), UInt32(256), UInt32(128)], id: \.self) { cap in
                    Button(cap == 0 ? "Cap: Full" : "Cap: \(cap)px") { model.maxEdge = cap }
                        .buttonStyle(.borderedProminent)
                        .tint(model.maxEdge == cap ? .accentColor : .gray)
                }
            }

            ZStack(alignment: .topLeading) {
                RoundedRectangle(cornerRadius: 8)
                    .fill(Color.secondary.opacity(0.15))
                    .frame(width: CGFloat(box.width), height: CGFloat(box.height))
                if let p = rep.placement {
                    Rectangle()
                        .fill(LinearGradient(colors: [.cyan, .indigo], startPoint: .topLeading, endPoint: .bottomTrailing))
                        .frame(width: CGFloat(p.dstW), height: CGFloat(p.dstH))
                        .offset(x: CGFloat(p.dstX), y: CGFloat(p.dstY))
                }
            }
            .frame(width: CGFloat(box.width), height: CGFloat(box.height), alignment: .topLeading)
            .clipped()
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.accentColor, lineWidth: 1.5))

            if let p = rep.placement {
                Text(
                    String(
                        format: "Decoded %ux%u | src(%.1f, %.1f, %.1fx%.1f) -> dst(%.1f, %.1f, %.1fx%.1f) | sampling=%@",
                        rep.decodedWidth, rep.decodedHeight,
                        p.srcX, p.srcY, p.srcW, p.srcH,
                        p.dstX, p.dstY, p.dstW, p.dstH,
                        String(describing: rep.sampling)
                    )
                )
                .font(.system(.caption, design: .monospaced))
            }
        }
        .padding(18)
        .frame(minWidth: 740, minHeight: 420, alignment: .topLeading)
    }
}
