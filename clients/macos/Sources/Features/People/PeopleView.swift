import KodosiBridge
import KodosiDesign
import SwiftUI

struct PeopleView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.personActions) private var personActions
    @State private var pendingRemoval: FriendEntry?
    @State private var copied = false
    @State private var sending = false
    @FocusState private var adding: Bool

    var body: some View {
        if !deps.account.isReady {
            SignInView(title: "Add the people you work with", message: "Friends can open the sessions you share. You can open theirs too.")
        } else {
            SteadyScrollView(page: .top) {
                VStack(alignment: .leading, spacing: 28) {
                    PageHeader(title: "Friends", facts: deps.people.facts) {
                        Button(action: copyInvite) {
                            Label(copied ? String(localized: "Invite copied") : String(localized: "Copy my invite"),
                                  icon: copied ? .check : .link)
                                .contentTransition(.symbolEffect(.replace))
                        }
                        .buttonStyle(.kodosi(copied ? .tinted : .secondary))
                        .accessibilityIdentifier("people.copyInvite")
                    }.arrive()
                    addCapsule.arrive(delay: 0.04)
                    if !deps.people.incoming.isEmpty || !deps.people.outgoing.isEmpty {
                        requests
                    }
                    if deps.people.friends.isEmpty {
                        EmptyState(title: "No friends yet", message: "Send your invite, or paste theirs above.") {
                            TogetherArt()
                        } actions: { EmptyView() }
                            .frame(height: 260)
                    } else {
                        friends
                    }
                    if !deps.people.blocked.isEmpty {
                        blocked
                    }
                }
                .padding(.horizontal, 36).padding(.top, 54).padding(.bottom, 36)
                .frame(maxWidth: 1100, alignment: .leading).frame(maxWidth: .infinity)
                .animation(theme.motion.spring, value: deps.people.friends.map(\.id))
                .animation(theme.motion.spring, value: deps.people.incoming.map(\.id))
                .animation(theme.motion.spring, value: deps.people.outgoing.map(\.id))
                .animation(theme.motion.spring, value: deps.people.blocked.map(\.id))
                .animation(theme.motion.snappy, value: copied)
            }
            .modifier(ShowsFriend())
            .asksBeforeRemoving($pendingRemoval)
            .turns($copied, to: false, after: .seconds(2))
        }
    }

    private var requests: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(deps.people.incoming) { request in
                FriendRequestCard(request: request, busy: deps.people.isBusy(request.handle), identifier: "people.request.\(request.handle)") {
                    deps.people.decline(request)
                } accept: {
                    deps.people.accept(request)
                } block: {
                    personActions.block(request)
                } report: {
                    personActions.report(request)
                }
                .transition(AnyTransition.rise)
            }
            ForEach(deps.people.outgoing) { request in
                OutgoingRequestCard(request: request, identifier: "people.request.cancel.\(request.handle)") { deps.people.cancel(request) }
                    .transition(AnyTransition.rise)
            }
        }
    }

    private var friends: some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 260, maximum: 360), spacing: 14, alignment: .top)], alignment: .leading, spacing: 14) {
            ForEach(deps.people.friends.enumerated(), id: \.element.id) { index, friend in
                FriendItem(friend: friend) { pendingRemoval = friend }
                    .arrive(delay: 0.04 * Double(min(index, 8) + 2))
            }
        }
    }

    private var blocked: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Blocked").appTextStyle(.subhead).foregroundStyle(theme.colors.inkMuted).padding(.leading, 4)
            ForEach(deps.people.blocked) { person in
                BlockedCard(person: person, identifier: "people.unblock.\(person.handle)") { deps.people.unblock(person) }
                    .transition(AnyTransition.rise)
            }
        }
    }

    private func copyInvite() {
        deps.commands.attempt {
            try await Pasteboard.copy(deps.people.invite())
            copied = true
        }
    }

    private var addCapsule: some View {
        @Bindable var workbench = deps.workbench
        let trimmed = workbench.friendDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        return HStack(spacing: 10) {
            Image(icon: .personAdd).font(scaled: 14, weight: .semibold)
                .foregroundStyle(adding ? theme.colors.accentStrong : theme.colors.inkFaint)
            TextField("Paste a friend's invite, or type a username", text: $workbench.friendDraft)
                .textFieldStyle(.plain).appTextStyle(.callout).focused($adding)
                .onSubmit { add(trimmed) }
                .accessibilityIdentifier("people.username")
            Button { add(trimmed) } label: {
                Text("Add friend").shimmer(sending)
            }
            .buttonStyle(.kodosi(.primary)).disabled(trimmed.isEmpty || sending)
            .accessibilityIdentifier("people.add")
        }
        .padding(.leading, 18).padding(.trailing, 7).frame(height: 48).frame(maxWidth: 620)
        .background {
            RaisedBackground(shape: Capsule(), fill: theme.colors.raised, elevation: adding ? .lifted : .resting)
        }
        .overlay { Capsule().strokeBorder(theme.colors.accent.opacity(adding ? 0.5 : 0), lineWidth: 1.5) }
        .animation(theme.motion.hover, value: adding)
    }

    private func add(_ name: String) {
        guard !name.isEmpty, !sending else { return }
        let draft = deps.workbench.friendDraft
        sending = true
        Task {
            defer { sending = false }
            do {
                try await deps.people.befriend(name)
                if deps.workbench.friendDraft == draft {
                    deps.workbench.friendDraft = ""
                }
            } catch {
                deps.commands.report(error)
            }
        }
    }
}

private struct ShowsFriend: ViewModifier {
    @Environment(AppDependencies.self) private var deps

    func body(content: Content) -> some View {
        let friend = deps.workbench.shownFriend
        ScrollViewReader { proxy in
            content.task(id: friend) {
                guard let friend else { return }
                proxy.scrollTo(friend, anchor: .center)
                try? await Task.sleep(for: .seconds(2))
                if deps.workbench.shownFriend == friend {
                    deps.workbench.shownFriend = nil
                }
            }
        }
    }
}

private struct FriendItem: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.personActions) private var personActions
    @State private var verifying = false
    @State private var invite = ""
    let friend: FriendEntry
    let remove: () -> Void

    var body: some View {
        let name = friend.personName
        FriendCard(friend: friend, shared: deps.sessions.sharedBy(friend.userId),
                   openSession: { deps.opener.open($0.id) }, trust: { deps.people.trust(friend) }, verify: { verifying.toggle() })
        {
            Menu {
                if !friend.isVerified {
                    Button("Verify with their invite…") { verifying = true }
                }
                Button("Remove…", role: .destructive, action: remove)
                Button("Block…", role: .destructive) { personActions.block(friend.person) }
                Button("Report…", role: .destructive) { personActions.report(friend.person) }
            } label: {
                Image(icon: .more).font(.system(size: 12, weight: .semibold)).foregroundStyle(theme.colors.inkFaint)
                    .frame(width: 26, height: 26).contentShape(Circle())
            }
            .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).fixedSize()
            .accessibilityLabel(Text("Options for \(name)"))
        } footer: {
            if verifying {
                HStack(spacing: 6) {
                    TextField("Paste the invite \(name) sent you", text: $invite)
                        .accessibilityIdentifier("people.verifyInvite.\(AccessibilityIdentifier.token(friend.id))")
                    Button("Verify") { deps.people.verify(friend, invite: invite) }
                        .buttonStyle(.kodosi(.primary, size: .small))
                        .disabled(invite.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || deps.people.isBusy(friend.handle))
                }
                .transition(AnyTransition.unfold)
            }
        }
        .overlay {
            RoundedRectangle(cornerRadius: Radius.xl, style: .continuous).strokeBorder(theme.colors.accent, lineWidth: 1.5)
                .opacity(deps.workbench.shownFriend == friend.userId ? 1 : 0)
                .allowsHitTesting(false)
        }
        .animation(theme.motion.hover, value: deps.workbench.shownFriend)
        .animation(theme.motion.spring, value: verifying)
        .onChange(of: friend.isVerified) { _, verified in
            if verified {
                verifying = false
                invite = ""
            }
        }
    }
}
