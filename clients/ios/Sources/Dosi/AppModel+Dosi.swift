import Foundation
import KodosiBridge

extension AppModel {
    private func trustedDosiComputer(_ device: String) -> MyDeviceEntry? {
        guard device != account.selfDeviceId else { return nil }
        return account.devices.first { $0.deviceId == device && !$0.recoveryKey }
    }

    func checkDosiTalkAccess() {
        guard account.isReady else { return endDosiTalk() }
        if let current = dosiTalk.computer, trustedDosiComputer(current.device) == nil {
            endDosiTalk()
        }
    }

    var dosiComputers: [DosiComputer] {
        var computers = account.computers.map { DosiComputer(device: $0.deviceId, name: $0.label) }
        if let last = dosi.snapshot?.last, !computers.contains(where: { $0.device == last.device }),
           let device = trustedDosiComputer(last.device)
        {
            computers.append(DosiComputer(device: device.deviceId, name: device.label))
        }
        return computers
    }

    var dosiComputer: DosiComputer? {
        if let current = dosiTalk.computer {
            return current
        }
        let computers = dosiComputers
        return computers.first { $0.device == dosiDevice }
            ?? computers.first { $0.device == dosi.snapshot?.last?.device }
            ?? computers.first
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
            guard accountEpoch == epoch, !lock.locked, dosiConnected else { return }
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
        guard inFront, dosiTalk.available, let computer = dosiTalkComputer else { return }
        let names = ["Dosi", "Kodosi"] + sessions.entries.filter { !$0.hidden }.map(\.name) + projects.entries.map(\.name)
        dosiTalk.begin(with: computer, names: names)
    }

    func answerDosi(_ item: DosiItem, _ choices: [String]) {
        Task {
            do {
                try await dosi.answer(item, choices: choices)
            } catch { notices.show(error.localizedDescription) }
        }
    }

    func renewDosi() {
        Task {
            do {
                try await dosi.renew()
            } catch { notices.show(error.localizedDescription) }
        }
    }
}
