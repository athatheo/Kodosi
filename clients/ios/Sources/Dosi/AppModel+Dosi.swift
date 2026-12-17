import Foundation
import KodosiBridge

extension AppModel {
    func trustedDosiComputer(_ device: String) -> DosiComputer? {
        guard device != account.selfDeviceId,
              let entry = account.devices.first(where: { $0.deviceId == device && !$0.recoveryKey })
        else { return nil }
        return DosiComputer(device: entry.deviceId, name: entry.label)
    }

    func checkDosiTalkAccess() {
        guard account.isReady else { return endDosiTalk() }
        if let current = dosiTalk.computer, trustedDosiComputer(current.device) == nil {
            endDosiTalk()
        }
    }

    var dosiComputers: [DosiComputer] {
        var computers = account.computers.map { DosiComputer(device: $0.deviceId, name: $0.label) }
        for case let id? in [dosiDevice, dosi.snapshot?.last?.device] where !computers.contains(where: { $0.device == id }) {
            if let computer = trustedDosiComputer(id) {
                computers.append(computer)
            }
        }
        return computers
    }

    var dosiComputer: DosiComputer? {
        if let current = dosiTalk.computer {
            return current
        }
        if let dosiDevice {
            return trustedDosiComputer(dosiDevice)
        }
        let computers = dosiComputers
        return computers.first { $0.device == dosi.snapshot?.last?.device } ?? computers.first
    }

    var dosiCanvas: RuntimeSession? {
        dosi.canvas(on: dosiComputer?.device)
    }

    func canvasSession(_ id: String) -> RuntimeSession? {
        sessions.session(id) ?? dosi.canvases.first { $0.id == id }
    }

    func view(dosiCanvas id: String?, insteadOf old: String?) {
        if let old {
            sessions.watch(old, false)
            sessions.disconnect(old)
        }
        guard let id else { return }
        sessions.watch(id, true)
        let epoch = accountEpoch
        Task {
            guard inFront, accountEpoch == epoch, sessions.watchingSessionId == id else { return }
            try? await sessions.open(id)
        }
    }

    func dosiAway(_ computer: DosiComputer) -> Bool {
        !account.onlineHosts.contains(computer.device)
    }

    var dosiConnected: Bool {
        account.isReady && dosi.snapshot?.shared == true && dosi.canSend
    }

    var dosiTalkComputer: DosiComputer? {
        guard dosiConnected, account.online, let computer = dosiComputer, !dosiAway(computer) else { return nil }
        return computer
    }

    func dosiTakesFiles(on computer: DosiComputer) -> Bool {
        guard let canvas = dosi.canvas(on: computer.device) else { return false }
        return canvas.isOwner && canvas.isConnected && sessions.watchingSessionId == canvas.id
    }

    func sendToDosi(_ text: String? = nil, sent: (() -> Void)? = nil) {
        guard dosiConnected, let computer = dosiComputer else { return }
        let epoch = accountEpoch
        Task {
            guard accountEpoch == epoch, !lock.locked, dosiConnected, trustedDosiComputer(computer.device) != nil else { return }
            if text == nil, !dosi.attachments.isEmpty, !dosiTakesFiles(on: computer) {
                return
            }
            do {
                if let text {
                    try await dosi.send(text, context: DosiContext(), to: computer)
                } else {
                    guard try await dosi.submit(context: DosiContext(), to: computer) else { return }
                }
                if accountEpoch == epoch {
                    sent?()
                }
            } catch {
                guard accountEpoch == epoch else { return }
                notices.show(error.localizedDescription)
            }
        }
    }

    func talkWithDosi() {
        guard inFront, dosiTalk.available, !talkingToWindow, let computer = dosiTalkComputer else { return }
        let names = ["Dosi", "Kodosi"] + sessions.entries.filter { !$0.hidden }.map(\.name) + projects.entries.map(\.name)
        dosiTalk.begin(with: computer, names: names)
    }

    var talkingToWindow: Bool {
        guard let session = dosiCanvas, session.hasDesktopRun else { return false }
        return sessions.canvas.desktop(session).usingMicrophone
    }
}
