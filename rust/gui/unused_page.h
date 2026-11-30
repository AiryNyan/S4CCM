// 도구 › 안 쓰는 CC 정리: 트레이·세이브에서 쓰이지 않는 심 생성·건축/구매 CC 를 찾아 비활성화하거나 지운다.
// (Python 판에는 없는 기능)
#pragma once

#include "common.h"

class UnusedPage : public Page {
public:
    std::function<void()> changed;   // 비활성화하거나 지운 뒤 (목록 다시 읽기)

    UnusedPage();
    bool hasRefresh() const override { return false; }
    void run();
    QTabWidget* tabWidget() const { return tabs; }

private:
    void show(const QJsonObject& res);
    QList<ItemPtr> checked() const;
    void setAll(bool on);
    void updateButtons();
    void apply(const QString& action);
    void pickTrays();
    void pickSaves();
    void updateSources();

    QPushButton *bRun, *bAll, *bNone, *bDisable, *bTrash, *bMore, *bMoreSaves;
    QCheckBox *cTray, *cSaves;
    QLabel *trayPick, *savePick;
    // 고른 트레이 키. 비어 있으면(has_value 가 false) 모든 트레이.
    std::optional<QStringList> trayKeys_;
    int trayTotal_ = 0;
    // 고른 세이브 파일 이름. 비어 있으면 모든 세이브.
    std::optional<QStringList> saveNames_;
    int saveTotal_ = 0;
    QLabel* summary;
    QTabWidget* tabs;
    QTreeWidget *unusedTree, *usedTree;
    bool filling_ = false;
};
