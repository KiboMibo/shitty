/*
 * Copyright (C) 2026 Shitty team
 * MIT licensed
 * See the file LICENSE.MIT for the full license.
 */

#include "bookmark_probe.h"

#include "bookmarks.h"
#include "composer.h"

#include <std/lib/buffer.h>
#include <std/mem/obj_pool.h>
#include <std/str/builder.h>
#include <std/str/view.h>
#include <std/tst/ut.h>

#include <plt/platform.h>
#include <plt/platform_headless.h>

#include <netinet/in.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/socket.h>
#include <unistd.h>

#if defined(__APPLE__)
    #include <mach/mach.h>
    #include <mach/thread_info.h>
#else
    #include <dirent.h>
#endif

using namespace stl;

namespace {
    bool target(const char* command, const char* host, const char* port) {
        StringBuilder gotHost;
        StringBuilder gotPort;
        if (!sshTarget(StringView(command), gotHost, gotPort)) {
            return false;
        }
        return StringView(gotHost) == StringView(host) && StringView(gotPort) == StringView(port);
    }

    // A listening socket on the loopback, its port in `port`.
    int listenLocally(char port[16]) {
        const int fd = socket(AF_INET, SOCK_STREAM, 0);
        STD_INSIST(fd >= 0);
        sockaddr_in address{};
        address.sin_family = AF_INET;
        address.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
        STD_INSIST(bind(fd, (sockaddr*)(&address), sizeof(address)) == 0);
        STD_INSIST(listen(fd, 4) == 0);
        socklen_t length = sizeof(address);
        STD_INSIST(getsockname(fd, (sockaddr*)(&address), &length) == 0);
        snprintf(port, 16, "%u", (unsigned)(ntohs(address.sin_port)));
        return fd;
    }

    // A mkdtemp() directory of this test's own, as quick_frame_store_ut
    // makes one: an empty HOME for the probe's ssh-config read.
    void makeTempDir(StringBuilder& dir) {
        const char* const directory = getenv("TMPDIR");
        dir << StringView(directory != nullptr ? directory : "/tmp") << StringView(u8"/bookmark_probe_ut.XXXXXX");
        STD_INSIST(mkdtemp(dir.cStr()) != nullptr);
    }

    // The process's live thread ids. The join is observable as the probe's
    // own id disappearing; a bare count is not enough in the full suite,
    // where other tests' threads come and go across the window.
    void threadIds(Vector<u64>& out) {
        out.clear();
#if defined(__APPLE__)
        thread_act_array_t list = nullptr;
        mach_msg_type_number_t count = 0;
        STD_INSIST(task_threads(mach_task_self(), &list, &count) == KERN_SUCCESS);
        for (mach_msg_type_number_t at = 0; at < count; ++at) {
            // task_threads hands out port NAMES, which are recycled once
            // deallocated - the same thread can carry a different name in
            // the next snapshot, and a new thread can inherit an old one.
            // THREAD_IDENTIFIER_INFO's thread_id is system-wide unique and
            // never reused, so it is the stable identity to track.
            thread_identifier_info_data_t info{};
            mach_msg_type_number_t infoCount = THREAD_IDENTIFIER_INFO_COUNT;
            if (thread_info(list[at], THREAD_IDENTIFIER_INFO, (thread_info_t)(&info), &infoCount) == KERN_SUCCESS) {
                out.pushBack((u64)(info.thread_id));
            }
            mach_port_deallocate(mach_task_self(), list[at]);
        }
        vm_deallocate(mach_task_self(), (vm_address_t)list, count * sizeof(thread_act_t));
#else
        DIR* const d = opendir("/proc/self/task");
        STD_INSIST(d != nullptr);
        while (const dirent* entry = readdir(d)) {
            const StringView name(entry->d_name);
            if (name == StringView(u8".") || name == StringView(u8"..")) {
                continue;
            }
            out.pushBack(name.stou());
        }
        closedir(d);
#endif
    }

    bool contains(const Vector<u64>& ids, u64 id) {
        for (u64 other : ids) {
            if (other == id) {
                return true;
            }
        }
        return false;
    }
}

STD_TEST_SUITE(BookmarkProbe) {
    STD_TEST(TheDestinationIsReadTheWaySshReadsItsArguments) {
        STD_INSIST(target("ssh prod", "prod", ""));
        STD_INSIST(target("ssh user@prod.example", "prod.example", ""));
        STD_INSIST(target("/usr/bin/ssh -p 2222 prod", "prod", "2222"));
        STD_INSIST(target("ssh -p2222 -A prod uptime", "prod", "2222"));
        // A value-taking option's value is not the destination.
        STD_INSIST(target("ssh -i ~/.ssh/key -o StrictHostKeyChecking=no -J bastion prod", "prod", ""));
        STD_INSIST(target("ssh -At prod", "prod", ""));
        STD_INSIST(target("ssh 'me@db 1'", "db 1", ""));
        STD_INSIST(target("ssh ssh://me@db.example:2200/x", "db.example", "2200"));
        STD_INSIST(target("ssh -- prod", "prod", ""));
    }

    STD_TEST(WhatIsNotAnSshCommandHasNoHost) {
        StringBuilder host;
        StringBuilder port;
        STD_INSIST(!sshTarget(StringView(u8"mosh prod"), host, port));
        STD_INSIST(!sshTarget(StringView(u8"sshfs prod:/ /mnt"), host, port));
        STD_INSIST(!sshTarget(StringView(u8"ssh"), host, port));
        STD_INSIST(!sshTarget(StringView(u8"ssh -p"), host, port));
        STD_INSIST(!sshTarget(StringView(), host, port));
    }

    // The alias's own block answers; another host's block and a later
    // block for the same alias do not.
    STD_TEST(AnAliasIsLookedUpInTheSshConfig) {
        const StringView config(u8"Host other\n"
                                "  HostName 10.0.0.9\n"
                                "  Port 2200\n"
                                "\n"
                                "Host prod prod-alt\n"
                                "    hostname=10.0.0.1\n"
                                "    PORT 2222\n"
                                "Host prod\n"
                                "    HostName 10.0.0.2\n");
        StringBuilder host;
        StringBuilder port;
        host << StringView(u8"prod");
        STD_INSIST(sshConfigTarget(config, StringView(u8"prod"), host, port));
        STD_INSIST(StringView(host) == StringView(u8"10.0.0.1"));
        STD_INSIST(StringView(port) == StringView(u8"2222"));

        StringBuilder plainHost;
        StringBuilder plainPort;
        plainHost << StringView(u8"elsewhere");
        STD_INSIST(sshConfigTarget(config, StringView(u8"elsewhere"), plainHost, plainPort));
        STD_INSIST(StringView(plainHost) == StringView(u8"elsewhere"));
        STD_INSIST(StringView(plainPort).empty());
    }

    // A host behind a bastion is not ssh's to reach directly, so it is not
    // probed: its own block, or every host's.
    STD_TEST(AHostBehindAProxyIsNotProbed) {
        StringBuilder host;
        StringBuilder port;
        STD_INSIST(!sshConfigTarget(StringView(u8"Host prod\n  ProxyJump bastion\n"), StringView(u8"prod"), host, port));
        STD_INSIST(!sshConfigTarget(StringView(u8"Host *\n  ProxyCommand nc %h %p\n"), StringView(u8"prod"), host, port));
        STD_INSIST(sshConfigTarget(StringView(u8"Host prod\n  ProxyJump none\n"), StringView(u8"prod"), host, port));
        STD_INSIST(sshConfigTarget(StringView(u8"Host other\n  ProxyJump bastion\n"), StringView(u8"prod"), host, port));
    }

    // A listening port answers; the same port once closed does not.
    STD_TEST(AHostAnswersWhenSomethingAcceptsTheConnection) {
        char port[16];
        const int fd = listenLocally(port);
        STD_INSIST(hostAnswers("127.0.0.1", port, 1000));
        close(fd);
        STD_INSIST(!hostAnswers("127.0.0.1", port, 1000));
    }

    // B2: the probe thread is joined by the destructor, not detached over
    // freed members. HOME points at an empty directory so the machine's real
    // ~/.ssh/config cannot shadow the fixture; a closed loopback port is
    // refused at once, so the first round answers quickly.
    STD_TEST(TheProbeThreadIsJoinedWhenTheProbeIsDestroyed) {
        StringBuilder dir;
        makeTempDir(dir);
        const char* const oldHome = getenv("HOME");
        StringBuilder savedHome;
        if (oldHome != nullptr) {
            savedHome << StringView(oldHome);
        }
        STD_INSIST(setenv("HOME", dir.cStr(), 1) == 0);
        Vector<u64> before;
        threadIds(before);
        Vector<u64> spawned;
        char port[16];
        const int fd = listenLocally(port);
        close(fd);
        StringBuilder command;
        command << StringView(u8"ssh -p ") << StringView(port) << StringView(u8" 127.0.0.1");
        {
            ObjPool::Ref pool = ObjPool::fromMemory();
            Composer& composer = *pool->make<Composer>(&*pool);
            composer.platform = plt::createHeadlessPlatform(*pool);
            BookmarkShelf shelf;
            shelf.items.pushBack(Bookmark{1, StringView(), StringView(command), StringView()});
            BookmarkProbe* const probe = BookmarkProbe::create(*pool, composer);
            probe->watch(shelf);
            Vector<u64> during;
            threadIds(during);
            for (u64 id : during) {
                if (!contains(before, id)) {
                    spawned.pushBack(id);
                }
            }
            // Premise: watch() added exactly one thread - the probe's own.
            // The snapshot is taken synchronously on the main thread right
            // after watch() returns, before the worker can reach any
            // thread-spawning call of its own (getaddrinfo is deep in the
            // round), so unrelated threads cannot enter `spawned`.
            STD_INSIST(spawned.length() == 1);
            // Premise: the thread really ran a round (refusal => unreachable).
            bool answered = false;
            for (int at = 0; at < 500 && !answered; ++at) {
                answered = probe->unreachable(1);
                if (!answered) {
                    usleep(10000);
                }
            }
            STD_INSIST(answered);
            // Releasing the pool runs ~BookmarkProbeImpl: broadcast + join.
        }
        // The join is the observable: the probe's own worker is gone by the
        // time the pool's destruction returns, not parked over freed memory.
        // Only the probe's id is tracked - other tests' threads may come and
        // go across the window without affecting the verdict.
        Vector<u64> after;
        threadIds(after);
        for (u64 id : spawned) {
            STD_INSIST(!contains(after, id));
        }
        if (oldHome != nullptr) {
            STD_INSIST(setenv("HOME", savedHome.cStr(), 1) == 0);
        } else {
            unsetenv("HOME");
        }
        Buffer dirBuf{StringView(dir)};
        STD_INSIST(rmdir(dirBuf.cStr()) == 0);
    }
}
