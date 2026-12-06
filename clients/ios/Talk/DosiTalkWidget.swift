import ActivityKit
import AppIntents
import SwiftUI
import WidgetKit

@main
struct KodosiTalkWidgets: WidgetBundle {
    var body: some Widget {
        DosiTalkWidget()
        DosiTalkControl()
    }
}

private struct DosiTalkControl: ControlWidget {
    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(kind: "com.kodosi.mobile.talk.start") {
            ControlWidgetButton(action: TalkWithDosi()) {
                Label("Talk with Dosi", systemImage: "waveform")
            }
        }
        .displayName("Talk with Dosi")
    }
}

/// An iPhone drops most changes that an app behind the lock screen makes to a Live Activity.
struct DosiTalkWidget: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: DosiTalkActivity.self) { context in
            HStack(spacing: 12) {
                DosiMark(size: 34)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: "Dosi").font(.headline)
                    TalkTime(started: context.attributes.started, alignment: .leading)
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
                Spacer(minLength: 8)
                StopKey(size: 40)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 14)
            .activityBackgroundTint(Color("Ground"))
            .activitySystemActionForegroundColor(.primary)
        } dynamicIsland: { context in
            DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    DosiMark(size: 34).padding(.leading, 6)
                }
                DynamicIslandExpandedRegion(.center) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: "Dosi").font(.headline)
                        TalkTime(started: context.attributes.started, alignment: .leading)
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    StopKey(size: 36).padding(.trailing, 6)
                }
            } compactLeading: {
                DosiMark(size: 20)
            } compactTrailing: {
                TalkTime(started: context.attributes.started, alignment: .trailing)
                    .font(.caption)
                    .foregroundStyle(Color("Accent"))
                    .frame(width: 44)
            } minimal: {
                DosiMark(size: 20)
            }
            .keylineTint(Color("Accent"))
        }
    }
}

private struct DosiMark: View {
    let size: CGFloat

    var body: some View {
        Image("kodosi.dosi.fill")
            .font(.system(size: size * 0.86, weight: .medium))
            .foregroundStyle(Color("Accent"))
            .frame(width: size, height: size)
            .accessibilityLabel(Text(verbatim: "Dosi"))
    }
}

private struct TalkTime: View {
    let started: Date
    let alignment: TextAlignment

    var body: some View {
        Text(timerInterval: started ... Date.distantFuture, countsDown: false)
            .monospacedDigit()
            .multilineTextAlignment(alignment)
    }
}

private struct StopKey: View {
    let size: CGFloat

    var body: some View {
        Button(intent: EndDosiTalk()) {
            RoundedRectangle(cornerRadius: size * 0.08, style: .continuous)
                .fill(Color("Accent"))
                .frame(width: size * 0.34, height: size * 0.34)
                .frame(width: size, height: size)
                .background(Color("Raised"), in: Circle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Text("Stop talking"))
    }
}
