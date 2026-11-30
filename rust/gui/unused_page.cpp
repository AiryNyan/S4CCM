#include "unused_page.h"

static const QString GROUP_LABEL_CAS = u"심 생성 (CAS)"_s;
static const QString GROUP_LABEL_BB = u"건축 / 구매"_s;

static QTreeWidget* makeTree(const QStringList& headers, const QList<int>& widths) {
    auto* tree = new QTreeWidget;
    tree->setHeaderLabels(headers);
    QHeaderView* header = tree->header();
    header->setSectionResizeMode(QHeaderView::Interactive);
    header->setStretchLastSection(true);
    header->setMinimumSectionSize(60);
    int col = 0;
    for (int w : widths)
        tree->setColumnWidth(col++, w);
    tree->setIconSize(QSize(40, 40));
    QObject::connect(tree, &QTreeWidget::itemDoubleClicked, tree, [](QTreeWidgetItem* wi, int) {
        const ItemPtr it = wi->data(0, Qt::UserRole).value<ItemPtr>();
        if (it)
            reveal(libAbs(it->relPath));
    });
    return tree;
}

// 분류 묶음(심 생성 / 건축·구매)별 머리 줄을 만든다.
static QTreeWidgetItem* groupRow(QTreeWidget* tree, QHash<QString, QTreeWidgetItem*>& tops, const QString& category) {
    const QString label = category.startsWith(u"bb."_s) ? GROUP_LABEL_BB : GROUP_LABEL_CAS;
    if (QTreeWidgetItem* t = tops.value(label))
        return t;
    auto* top = new QTreeWidgetItem(tree, QStringList{label});
    QFont bold;
    bold.setBold(true);
    top->setFont(0, bold);
    top->setFirstColumnSpanned(true);
    top->setExpanded(true);
    tops.insert(label, top);
    return top;
}

static QTreeWidgetItem* itemRow(QTreeWidgetItem* parent, const ItemPtr& it, const QStringList& cols, bool checkable, bool checked) {
    auto* ch = new QTreeWidgetItem(parent, cols);
    ch->setIcon(0, itemIcon(*it));
    ch->setToolTip(0, it->relPath);
    ch->setData(0, Qt::UserRole, QVariant::fromValue(it));
    if (checkable) {
        ch->setFlags(ch->flags() | Qt::ItemIsUserCheckable);
        ch->setCheckState(0, checked ? Qt::Checked : Qt::Unchecked);
    }
    return ch;
}

// 이 화면의 "상태" 칸: "사용 중"(활성)이 "쓰이는 CC" 와 헷갈리지 않게 따로 부른다.
static QString onOff(const QString& status) {
    return status == u"active"_s ? u"켜짐"_s : status == u"disabled"_s ? u"비활성"_s : statusLabel(status);
}

// 심 생성 묶음을 먼저, 건축 / 구매를 뒤에 둔다. 묶음마다 개수를 붙인다.
static void countTops(QTreeWidget* tree) {
    for (int i = 0; i < tree->topLevelItemCount(); ++i)
        if (tree->topLevelItem(i)->text(0) == GROUP_LABEL_BB && i + 1 < tree->topLevelItemCount()) {
            QTreeWidgetItem* bb = tree->takeTopLevelItem(i);
            tree->addTopLevelItem(bb);
            bb->setExpanded(true);
            break;
        }
    for (int i = 0; i < tree->topLevelItemCount(); ++i) {
        QTreeWidgetItem* top = tree->topLevelItem(i);
        top->setText(0, top->text(0).section(u"  ("_s, 0, 0) + u"  (%1개)"_s.arg(top->childCount()));
    }
}

UnusedPage::UnusedPage() {
    auto* lay = new QVBoxLayout(this);
    lay->setContentsMargins(20, 16, 20, 16);
    lay->setSpacing(10);
    lay->addWidget(pageTitle(
        u"안 쓰는 CC 정리"_s,
        u"살펴보는 곳\n"
        u"• 트레이: 저장한 가족(심), 부지, 방\n"
        u"• 세이브(Slot_*.save, 자동 백업 제외): 모든 심(마을 주민 포함)의 옷차림·헤어·메이크업·스킨·슬라이더 등,\n"
        u"  모든 부지에 놓인 물건·벽지·바닥\n"
        u"\n"
        u"정리 대상 (쓰는지 확인하는 CC)\n"
        u"• 심 생성: 헤어, 수염, 모자, 상의, 하의, 전신, 신발, 양말/스타킹, 액세서리, 메이크업, 스킨/디테일,\n"
        u"  눈동자, 타투, 슬라이더, 펫 CAS, 기타 CAS\n"
        u"• 건축 / 구매: 가구·장식 등 구매 모드 물건, 벽지·바닥·문·창문·지붕·계단·기둥·울타리 등 건축 모드 항목"_s));

    // 살펴볼 곳: 트레이 / 세이브 파일 (하나만 또는 둘 다)
    auto* src = new QHBoxLayout;
    src->setSpacing(8);
    src->addWidget(new QLabel(u"살펴볼 곳:"_s));
    cTray = new QCheckBox(u"트레이"_s);
    cTray->setChecked(true);
    src->addWidget(cTray);
    bMore = new QPushButton(u"더보기…"_s);
    bMore->setToolTip(u"검사할 트레이를 따로 고릅니다. 고르지 않으면 모든 트레이를 살펴봅니다."_s);
    connect(bMore, &QPushButton::clicked, this, [this] { pickTrays(); });
    src->addWidget(bMore);
    trayPick = mutedLabel();
    src->addWidget(trayPick);
    src->addSpacing(16);
    cSaves = new QCheckBox(u"세이브 파일"_s);
    cSaves->setChecked(true);
    src->addWidget(cSaves);
    bMoreSaves = new QPushButton(u"더보기…"_s);
    bMoreSaves->setToolTip(u"검사할 세이브 파일을 따로 고릅니다. 고르지 않으면 모든 세이브를 살펴봅니다."_s);
    connect(bMoreSaves, &QPushButton::clicked, this, [this] { pickSaves(); });
    src->addWidget(bMoreSaves);
    savePick = mutedLabel();
    src->addWidget(savePick);
    src->addStretch(1);
    connect(cTray, &QCheckBox::toggled, this, [this] { updateSources(); });
    connect(cSaves, &QCheckBox::toggled, this, [this] { updateSources(); });
    lay->addLayout(src);

    auto* top = new QHBoxLayout;
    bRun = new QPushButton(u"검사 시작"_s);
    bRun->setObjectName(u"primary"_s);
    connect(bRun, &QPushButton::clicked, this, [this] { run(); });
    top->addWidget(bRun);
    summary = new QLabel;
    summary->setWordWrap(true);
    top->addWidget(summary, 1);
    lay->addLayout(top);

    unusedTree = makeTree({u"파일"_s, u"분류"_s, u"크기"_s, u"상태"_s, u"위치"_s}, {420, 160, 80, 80});
    usedTree = makeTree({u"파일"_s, u"분류"_s, u"쓰이는 곳"_s}, {360, 160});
    connect(unusedTree, &QTreeWidget::itemChanged, this, [this](QTreeWidgetItem*, int) {
        if (!filling_)
            updateButtons();
    });
    tabs = new QTabWidget;
    tabs->addTab(unusedTree, u"안 쓰는 CC"_s);
    tabs->addTab(usedTree, u"사용 중"_s);
    lay->addWidget(tabs, 1);

    auto* bot = new QHBoxLayout;
    bAll = new QPushButton(u"안 쓰는 CC 모두 체크"_s);
    connect(bAll, &QPushButton::clicked, this, [this] { setAll(true); });
    bNone = new QPushButton(u"모두 체크 해제"_s);
    connect(bNone, &QPushButton::clicked, this, [this] { setAll(false); });
    bot->addWidget(bAll);
    bot->addWidget(bNone);
    bot->addStretch(1);
    bDisable = new QPushButton(u"체크한 CC 비활성화"_s);
    connect(bDisable, &QPushButton::clicked, this, [this] { apply(u"disable"_s); });
    bTrash = new QPushButton(u"체크한 CC 휴지통으로"_s);
    bTrash->setObjectName(u"danger"_s);
    connect(bTrash, &QPushButton::clicked, this, [this] { apply(u"trash"_s); });
    bot->addWidget(bDisable);
    bot->addWidget(bTrash);
    lay->addLayout(bot);
    updateButtons();
    updateSources();
}

void UnusedPage::updateSources() {
    bMore->setEnabled(cTray->isChecked());
    trayPick->setEnabled(cTray->isChecked());
    trayPick->setText(trayKeys_ ? u"(%1개 중 %2개 선택)"_s.arg(trayTotal_).arg(trayKeys_->size()) : u"(모든 트레이)"_s);
    bMoreSaves->setEnabled(cSaves->isChecked());
    savePick->setEnabled(cSaves->isChecked());
    savePick->setText(saveNames_ ? u"(%1개 중 %2개 선택)"_s.arg(saveTotal_).arg(saveNames_->size()) : u"(모든 세이브)"_s);
    bRun->setEnabled(cTray->isChecked() || cSaves->isChecked());
}

namespace {
struct PickRow {
    QString key, text, icon;
};
}

// 체크 목록 창. 확인하면 true 와 함께 고른 키를 돌려준다 (모두 고르면 nullopt = 전체).
static bool pickRows(QWidget* parent, const QString& title, const QString& hint, const QList<PickRow>& rows,
                     std::optional<QStringList>& current, int& total) {
    QDialog dlg(parent);
    dlg.setWindowTitle(title);
    dlg.resize(560, 520);
    auto* lay = new QVBoxLayout(&dlg);
    lay->addWidget(mutedLabel(hint));
    auto* view = new QListWidget;
    view->setIconSize(QSize(48, 48));
    for (const PickRow& r : rows) {
        auto* row = new QListWidgetItem(r.text, view);
        if (!r.icon.isEmpty())
            row->setIcon(QIcon(r.icon));
        row->setData(Qt::UserRole, r.key);
        row->setFlags(row->flags() | Qt::ItemIsUserCheckable);
        row->setCheckState(!current || current->contains(r.key) ? Qt::Checked : Qt::Unchecked);
    }
    QObject::connect(view, &QListWidget::itemClicked, view, [](QListWidgetItem* row) {
        // 줄 어디를 눌러도 체크가 바뀌게
        row->setCheckState(row->checkState() == Qt::Checked ? Qt::Unchecked : Qt::Checked);
    });
    lay->addWidget(view, 1);
    auto* bar = new QHBoxLayout;
    auto setAllRows = [view](bool on) {
        for (int i = 0; i < view->count(); ++i)
            view->item(i)->setCheckState(on ? Qt::Checked : Qt::Unchecked);
    };
    auto* bAllRows = new QPushButton(u"모두 체크"_s);
    QObject::connect(bAllRows, &QPushButton::clicked, &dlg, [setAllRows] { setAllRows(true); });
    auto* bNoRows = new QPushButton(u"모두 해제"_s);
    QObject::connect(bNoRows, &QPushButton::clicked, &dlg, [setAllRows] { setAllRows(false); });
    bar->addWidget(bAllRows);
    bar->addWidget(bNoRows);
    bar->addStretch(1);
    auto* ok = new QPushButton(u"확인"_s);
    ok->setObjectName(u"primary"_s);
    ok->setDefault(true);
    auto* cancel = new QPushButton(u"취소"_s);
    QObject::connect(ok, &QPushButton::clicked, &dlg, [&dlg, view, title] {
        for (int i = 0; i < view->count(); ++i)
            if (view->item(i)->checkState() == Qt::Checked) {
                dlg.accept();
                return;
            }
        QMessageBox::warning(&dlg, title, u"하나 이상 체크하세요."_s);
    });
    QObject::connect(cancel, &QPushButton::clicked, &dlg, &QDialog::reject);
    bar->addWidget(ok);
    bar->addWidget(cancel);
    lay->addLayout(bar);
    if (dlg.exec() != QDialog::Accepted)
        return false;
    QStringList keys;
    for (int i = 0; i < view->count(); ++i)
        if (view->item(i)->checkState() == Qt::Checked)
            keys << view->item(i)->data(Qt::UserRole).toString();
    total = view->count();
    if (keys.size() == view->count())
        current.reset();   // 모두 고르면 "전체" (나중에 새로 생긴 것도 포함)
    else
        current = keys;
    return true;
}

void UnusedPage::pickTrays() {
    QJsonArray list;
    try {
        // 트레이가 많으면 썸네일을 만드느라 오래 걸릴 수 있어 로딩 창에서 읽는다.
        list = runWithLoading(
                   this, u"트레이 목록을 읽는 중"_s,
                   [](const LoadProgress& progress) { return coreCall("unused.trays", {}, phased(progress, QString())); },
                   Quips::Unused)
                   .toArray();
    } catch (const CoreError& ex) {
        QMessageBox::warning(this, u"트레이 고르기"_s, u"트레이를 읽지 못했습니다: "_s + ex.msg);
        return;
    }
    if (list.isEmpty()) {
        QMessageBox::information(this, u"트레이 고르기"_s, u"트레이에 저장된 항목이 없습니다."_s);
        return;
    }
    QList<PickRow> rows;
    for (const auto& v : list) {
        const QJsonObject o = v.toObject();
        QStringList sims;
        for (const auto& x : o["sims"_L1].toArray())
            sims << x.toString();
        QString text = o["name"_L1].toString() + u"   ·  "_s + o["kind_label"_L1].toString();
        if (!sims.isEmpty())
            text += u"\n"_s + sims.join(u", "_s);
        rows << PickRow{o["key"_L1].toString(), text, o["thumb"_L1].toString()};
    }
    if (pickRows(this, u"검사할 트레이 고르기"_s, u"체크한 트레이 항목만 살펴봅니다. 모두 체크하면 모든 트레이를 살펴봅니다."_s, rows, trayKeys_, trayTotal_))
        updateSources();
}

void UnusedPage::pickSaves() {
    QJsonArray list;
    try {
        list = coreCall("unused.saves").toArray();
    } catch (const CoreError& ex) {
        QMessageBox::warning(this, u"세이브 고르기"_s, u"세이브 폴더를 읽지 못했습니다: "_s + ex.msg);
        return;
    }
    if (list.isEmpty()) {
        QMessageBox::information(this, u"세이브 고르기"_s, u"세이브 파일이 없습니다."_s);
        return;
    }
    QList<PickRow> rows;
    for (const auto& v : list) {
        const QJsonObject o = v.toObject();
        const QString when = QDateTime::fromSecsSinceEpoch(qint64(o["mtime"_L1].toDouble())).toString(u"yyyy-MM-dd HH:mm"_s);
        const QString key = o["key"_L1].toString();
        rows << PickRow{key, u"%1\n%2 저장 · %3"_s.arg(key, when, humanSize(o["size"_L1].toInteger())), QString()};
    }
    if (pickRows(this, u"검사할 세이브 고르기"_s,
                 u"체크한 세이브 파일만 살펴봅니다. 모두 체크하면 모든 세이브를 살펴봅니다.\n자동 백업(.ver0 등)은 목록에 없습니다. 최근에 저장한 순서입니다."_s,
                 rows, saveNames_, saveTotal_))
        updateSources();
}

void UnusedPage::run() {
    if (coreCall("launcher.running").toBool()
        && !confirm(this, u"안 쓰는 CC 정리"_s,
                    u"게임이 켜져 있습니다.\n저장하지 않은 내용은 세이브에 없어서, 지금 쓰고 있는 CC가 '안 씀'으로 나올 수 있습니다.\n\n그래도 검사할까요?"_s))
        return;
    if (!cTray->isChecked() && !cSaves->isChecked()) {
        QMessageBox::warning(this, u"안 쓰는 CC 정리"_s, u"살펴볼 곳을 하나 이상 고르세요. (트레이, 세이브 파일)"_s);
        return;
    }
    QJsonObject args{{"trays"_L1, cTray->isChecked()}, {"saves"_L1, cSaves->isChecked()}};
    if (cTray->isChecked() && trayKeys_)
        args.insert("tray_keys"_L1, QJsonArray::fromStringList(*trayKeys_));
    if (cSaves->isChecked() && saveNames_)
        args.insert("save_names"_L1, QJsonArray::fromStringList(*saveNames_));
    QJsonObject res;
    try {
        res = runWithLoading(
                  this, u"사용 중인 CC를 찾는 중"_s,
                  [args](const LoadProgress& progress) { return coreCall("unused.scan", args, phased(progress, QString())); },
                  Quips::Unused)
                  .toObject();
    } catch (const CoreError& ex) {
        QMessageBox::warning(this, u"안 쓰는 CC 정리"_s, u"검사 중 오류: "_s + ex.msg);
        return;
    }
    show(res);
}

void UnusedPage::show(const QJsonObject& res) {
    filling_ = true;
    unusedTree->clear();
    usedTree->clear();
    QHash<QString, QTreeWidgetItem*> tops;
    qint64 unusedBytes = 0;
    const QJsonArray unused = res["unused"_L1].toArray();
    for (const auto& v : unused) {
        const ItemPtr it = itemFrom(v);
        unusedBytes += it->size;
        itemRow(groupRow(unusedTree, tops, it->category), it,
                {it->name, categoryPathLabel(it->category), humanSize(it->size), onOff(it->status), rsplitHead(it->relPath)}, true, true);
    }
    tops.clear();
    const QJsonArray used = res["used"_L1].toArray();
    for (const auto& v : used) {
        const ItemPtr it = itemFrom(v);
        QStringList src;
        for (const auto& s : v.toObject()["sources"_L1].toArray())
            src << s.toString();
        QTreeWidgetItem* row = itemRow(groupRow(usedTree, tops, it->category), it, {it->name, categoryPathLabel(it->category), src.join(u"  /  "_s)}, false, false);
        row->setToolTip(2, src.join(u'\n'));
    }
    for (QTreeWidget* t : {unusedTree, usedTree})
        countTops(t);
    tabs->setTabText(0, u"안 쓰는 CC (%1)"_s.arg(unused.size()));
    tabs->setTabText(1, u"사용 중 (%1)"_s.arg(used.size()));
    tabs->setCurrentIndex(0);

    QStringList saves;
    for (const auto& s : res["saves"_L1].toArray())
        saves << s.toString();
    QStringList looked;
    if (cTray->isChecked())
        looked << u"트레이 항목 %1개"_s.arg(res["trays"_L1].toInt());
    if (cSaves->isChecked())
        looked << u"세이브 %1개(%2)"_s.arg(saves.size()).arg(saves.isEmpty() ? u"없음"_s : saves.join(u", "_s));
    QString text = u"%1를 살펴봤습니다.  사용 중 %2개 · 안 쓰는 CC %3개 (%4)"_s
                       .arg(looked.join(u" · "_s))
                       .arg(used.size())
                       .arg(unused.size())
                       .arg(humanSize(unusedBytes));
    summary->setText(text);
    filling_ = false;
    updateButtons();

    QStringList errors;
    for (const auto& e : res["errors"_L1].toArray())
        errors << e.toString();
    if (!errors.isEmpty())
        QMessageBox::warning(this, u"안 쓰는 CC 정리"_s,
                             u"읽지 못한 세이브가 있습니다. 이 세이브에서 쓰는 CC는 '안 씀'으로 나올 수 있으니 정리 전에 확인하세요.\n\n"_s
                                 + errors.mid(0, 10).join(u'\n'));
}

QList<ItemPtr> UnusedPage::checked() const {
    QList<ItemPtr> out;
    for (int i = 0; i < unusedTree->topLevelItemCount(); ++i) {
        QTreeWidgetItem* top = unusedTree->topLevelItem(i);
        for (int j = 0; j < top->childCount(); ++j)
            if (top->child(j)->checkState(0) == Qt::Checked)
                out << top->child(j)->data(0, Qt::UserRole).value<ItemPtr>();
    }
    return out;
}

void UnusedPage::setAll(bool on) {
    filling_ = true;
    for (int i = 0; i < unusedTree->topLevelItemCount(); ++i) {
        QTreeWidgetItem* top = unusedTree->topLevelItem(i);
        for (int j = 0; j < top->childCount(); ++j)
            top->child(j)->setCheckState(0, on ? Qt::Checked : Qt::Unchecked);
    }
    filling_ = false;
    updateButtons();
}

void UnusedPage::updateButtons() {
    const QList<ItemPtr> items = checked();
    const bool any = !items.isEmpty();
    bDisable->setEnabled(any);
    bTrash->setEnabled(any);
    bAll->setEnabled(unusedTree->topLevelItemCount() > 0);
    bNone->setEnabled(any);
    bDisable->setText(any ? u"체크한 CC 비활성화 (%1개)"_s.arg(items.size()) : u"체크한 CC 비활성화"_s);
    bTrash->setText(any ? u"체크한 CC 휴지통으로 (%1개)"_s.arg(items.size()) : u"체크한 CC 휴지통으로"_s);
}

// 확인 창에 보여 줄 용량과 이름 목록 (최대 10개).
static std::pair<qint64, QString> describe(const QList<ItemPtr>& items) {
    qint64 bytes = 0;
    for (const auto& i : items)
        bytes += i->size;
    QStringList lines;
    for (const auto& i : items.mid(0, 10))
        lines << u"· "_s + i->name;
    return {bytes, lines.join(u'\n') + (items.size() > 10 ? u"\n… 외 %1개"_s.arg(items.size() - 10) : QString())};
}

void UnusedPage::apply(const QString& action) {
    const QList<ItemPtr> items = checked();
    if (items.isEmpty())
        return;
    if (!gameClosedOrWarn(this, u"안 쓰는 CC 정리"_s))
        return;
    try {
        if (action == u"trash"_s) {
            const auto [bytes, names] = describe(items);
            if (!confirm(this, u"안 쓰는 CC 정리"_s,
                         u"%1개 (%2)를 휴지통으로 보낼까요?\n휴지통을 비우기 전까지는 휴지통에서 되살릴 수 있습니다.\n\n%3"_s.arg(items.size()).arg(humanSize(bytes), names)))
                return;
            const QJsonArray ids = idsOf(items);
            const QJsonObject res = runWithLoading(
                                        this, u"CC를 휴지통으로 보내는 중"_s,
                                        [ids](const LoadProgress&) { return coreCall("lib.trash", {{"ids"_L1, ids}}); }, Quips::Unused, false)
                                        .toObject();
            QStringList failed;
            for (const auto& f : res["failed"_L1].toArray())
                failed << f.toString();
            if (!failed.isEmpty())   // 일부는 보냈을 수 있으니 아래에서 다시 검사한다
                QMessageBox::warning(this, u"안 쓰는 CC 정리"_s,
                                     u"휴지통으로 보내지 못한 항목이 있습니다. 게임이 켜져 있으면 끈 뒤 다시 해 보세요.\n\n"_s + failed.mid(0, 10).join(u'\n'));
        } else {
            QList<ItemPtr> active;   // 이미 비활성인 것은 옮기지 않는다
            for (const auto& i : items)
                if (i->status == u"active"_s)
                    active << i;
            if (active.isEmpty()) {
                QMessageBox::information(this, u"안 쓰는 CC 정리"_s, u"체크한 CC가 모두 이미 비활성 상태입니다."_s);
                return;
            }
            const auto [bytes, names] = describe(active);
            if (!confirm(this, u"안 쓰는 CC 정리"_s,
                         u"%1개 (%2)를 비활성화할까요? (Mods 밖으로 옮김)\n라이브러리 › 비활성에서 언제든 되돌릴 수 있습니다.\n\n%3"_s.arg(active.size()).arg(humanSize(bytes), names)))
                return;
            const QJsonArray ids = idsOf(active);
            const QString label = u"안 쓰는 CC 정리 (%1개)"_s.arg(active.size());
            runWithLoading(
                this, u"CC를 비활성화하는 중"_s,
                [ids, label](const LoadProgress& progress) {
                    return coreCall("lib.set_status", {{"ids"_L1, ids}, {"to"_L1, u"disabled"_s}, {"label"_L1, label}}, phased(progress, QString()));
                },
                Quips::Unused);
        }
    } catch (const CoreError& ex) {
        // 작업 자체가 거부되거나 실패했다: 오류만 알리고 다시 검사하지 않는다.
        QMessageBox::warning(this, u"안 쓰는 CC 정리"_s, u"정리 중 오류: "_s + ex.msg);
        if (changed)
            changed();   // 중간까지 옮겨졌을 수 있으니 라이브러리는 다시 읽는다
        return;
    }
    if (changed)
        changed();
    run();
}
