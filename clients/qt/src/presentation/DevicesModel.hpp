#pragma once

#include <QObject>
#include <QStringList>
#include <QVariantList>
#include <QVariantMap>

namespace kodosi {
class Workspace;

class DevicesModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantList devices READ devices NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList requests READ requests NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList waitingRequests READ waitingRequests NOTIFY changed FINAL)
    Q_PROPERTY(bool approvalNoticeDismissed READ approvalNoticeDismissed NOTIFY changed FINAL)
    Q_PROPERTY(QString approvalCode READ approvalCode NOTIFY changed FINAL)
    Q_PROPERTY(QStringList approvalQr READ approvalQr NOTIFY changed FINAL)
    Q_PROPERTY(QString offerState READ offerState NOTIFY changed FINAL)
    Q_PROPERTY(QStringList offerQr READ offerQr NOTIFY changed FINAL)
    Q_PROPERTY(QString offerDetail READ offerDetail NOTIFY changed FINAL)
    Q_PROPERTY(QString notice READ notice NOTIFY changed FINAL)
    Q_PROPERTY(bool localDeviceEnrolled READ localDeviceEnrolled NOTIFY changed FINAL)
    Q_PROPERTY(QString selfDeviceId READ selfDeviceId NOTIFY changed FINAL)
    Q_PROPERTY(QString newRecoveryKey READ newRecoveryKey NOTIFY changed FINAL)
    Q_PROPERTY(bool hasRecoveryKey READ hasRecoveryKey NOTIFY changed FINAL)
    Q_PROPERTY(bool hasOtherDevices READ hasOtherDevices NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList computers READ computers NOTIFY changed FINAL)
    Q_PROPERTY(QString keepAwake READ keepAwake NOTIFY changed FINAL)
    Q_PROPERTY(QVariantMap power READ power NOTIFY changed FINAL)
    // The icon of each computer whose system Kodosi knows, by device; the empty id is this computer.
    Q_PROPERTY(QVariantMap computerIcons READ computerIcons NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList asleep READ asleep NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList machines READ machines NOTIFY changed FINAL)
    Q_PROPERTY(QString checkedLabel READ checkedLabel NOTIFY changed FINAL)
    Q_PROPERTY(QVariantMap pendingReset READ pendingReset NOTIFY changed FINAL)
    Q_PROPERTY(QVariantMap waitingReset READ waitingReset NOTIFY changed FINAL)

public:
    explicit DevicesModel(Workspace& workspace);

    QVariantList devices() const { return m_devices; }
    QVariantList requests() const { return m_requests; }
    QVariantList waitingRequests() const;
    bool approvalNoticeDismissed() const { return m_approvalNoticeDismissed; }
    QString approvalCode() const { return m_approvalCode; }
    QStringList approvalQr() const { return m_approvalQr; }
    QString offerState() const { return m_offerState; }
    QStringList offerQr() const { return m_offerQr; }
    QString offerDetail() const { return m_offerDetail; }
    QString notice() const { return m_notice; }
    bool localDeviceEnrolled() const { return m_enrolled; }
    QString selfDeviceId() const { return m_selfDeviceId; }
    QString newRecoveryKey() const { return m_newRecoveryKey; }
    bool hasRecoveryKey() const;
    bool hasOtherDevices() const;
    QVariantList computers() const;
    QString keepAwake() const { return m_keepAwake; }
    QVariantMap power() const { return m_power; }
    QVariantMap computerIcons() const;
    QVariantList asleep() const;
    QVariantList machines() const;
    QString checkedLabel() const { return m_checkedLabel; }
    QVariantMap pendingReset() const { return m_pendingReset; }
    QVariantMap waitingReset() const;

    Q_INVOKABLE void revoke(const QString& deviceId);
    Q_INVOKABLE void sleep(const QString& deviceId);
    Q_INVOKABLE void setKeepAwake(const QString& keepAwake, const QString& deviceId = {});
    Q_INVOKABLE void wake(const QString& deviceId);
    Q_INVOKABLE void testWake(const QString& deviceId);
    Q_INVOKABLE void approve(const QString& code);
    Q_INVOKABLE void confirmApproval();
    Q_INVOKABLE void dropApproval();
    Q_INVOKABLE void requestApproval();
    Q_INVOKABLE void cancelApproval();
    Q_INVOKABLE void offer();
    Q_INVOKABLE void endOffer();
    Q_INVOKABLE void startFresh();
    Q_INVOKABLE void stopReset();
    Q_INVOKABLE void makeRecoveryKey();
    Q_INVOKABLE void useRecoveryKey(const QString& key);
    Q_INVOKABLE void copyNewRecoveryKey();
    Q_INVOKABLE void forgetNewRecoveryKey();
    Q_INVOKABLE void dismissRequests();
    Q_INVOKABLE void dismissApprovalNotice();

signals:
    void changed();

private:
    friend class Workspace;

    Workspace& m_workspace;
    QVariantList m_devices;
    QVariantList m_requests;
    QStringList m_dismissedRequests;
    QVariantMap m_pendingReset;
    QString m_dismissedReset;
    QStringList m_hosts;
    QVariantMap m_power;
    QString m_approvalCode;
    QStringList m_approvalQr;
    QString m_offerState;
    QStringList m_offerQr;
    QString m_offerDetail;
    QString m_checkedCode;
    QString m_checkedLabel;
    QString m_checkRequest;
    QString m_notice;
    QString m_selfDeviceId;
    QString m_newRecoveryKey;
    bool m_enrolled = false;
    bool m_approvalNoticeDismissed = false;
    QString m_keepAwake = QStringLiteral("agents");

    void reset();
};
}
