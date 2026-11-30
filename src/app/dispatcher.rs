use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::time::Duration;

pub type Task = Box<dyn FnOnce()>;
type Handler<E> = Box<dyn FnMut(E)>;

pub struct Dispatcher<E: 'static> {
    inner: Rc<Inner<E>>,
}

struct Inner<E> {
    queue: RefCell<VecDeque<E>>,
    drain_pending: Cell<bool>,
    draining: Cell<bool>,
    handler: RefCell<Option<Handler<E>>>,
    schedule: Box<dyn Fn(Task)>,
}

impl<E: 'static> Dispatcher<E> {
    pub fn new(schedule: impl Fn(Task) + 'static) -> Self {
        Self {
            inner: Rc::new(Inner {
                queue: RefCell::new(VecDeque::new()),
                drain_pending: Cell::new(false),
                draining: Cell::new(false),
                handler: RefCell::new(None),
                schedule: Box::new(schedule),
            }),
        }
    }

    pub fn on_event_loop() -> Self {
        Self::new(|task| slint::Timer::single_shot(Duration::ZERO, task))
    }

    pub fn set_handler(&self, handler: impl FnMut(E) + 'static) {
        *self.inner.handler.borrow_mut() = Some(Box::new(handler));
    }

    pub fn post(&self, event: E) {
        self.inner.queue.borrow_mut().push_back(event);
        if self.inner.drain_pending.replace(true) {
            return;
        }
        let inner: Weak<Inner<E>> = Rc::downgrade(&self.inner);
        (self.inner.schedule)(Box::new(move || {
            if let Some(inner) = inner.upgrade() {
                inner.drain();
            }
        }));
    }

    pub fn flush(&self) {
        self.inner.drain();
    }
}

impl<E> Clone for Dispatcher<E> {
    fn clone(&self) -> Self {
        Self {
            inner: Rc::clone(&self.inner),
        }
    }
}

impl<E> Inner<E> {
    fn drain(&self) {
        if self.draining.replace(true) {
            return;
        }
        loop {
            let next = self.queue.borrow_mut().pop_front();
            let Some(event) = next else {
                break;
            };
            if let Some(handler) = self.handler.borrow_mut().as_mut() {
                handler(event);
            }
        }
        self.draining.set(false);
        self.drain_pending.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct ManualScheduler {
        tasks: Rc<RefCell<Vec<Task>>>,
    }

    impl ManualScheduler {
        fn dispatcher(&self) -> Dispatcher<u32> {
            let tasks = Rc::clone(&self.tasks);
            Dispatcher::new(move |task| tasks.borrow_mut().push(task))
        }

        fn pending(&self) -> usize {
            self.tasks.borrow().len()
        }

        fn run_all(&self) {
            loop {
                let next = self.tasks.borrow_mut().drain(..).collect::<Vec<_>>();
                if next.is_empty() {
                    break;
                }
                for task in next {
                    task();
                }
            }
        }
    }

    fn recorder(dispatcher: &Dispatcher<u32>) -> Rc<RefCell<Vec<u32>>> {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&seen);
        dispatcher.set_handler(move |event| sink.borrow_mut().push(event));
        seen
    }

    #[test]
    fn posting_never_runs_the_handler_inline() {
        let scheduler = ManualScheduler::default();
        let dispatcher = scheduler.dispatcher();
        let seen = recorder(&dispatcher);
        dispatcher.post(1);
        assert!(seen.borrow().is_empty());
        scheduler.run_all();
        assert_eq!(*seen.borrow(), vec![1]);
    }

    #[test]
    fn a_burst_of_posts_schedules_one_drain_in_fifo_order() {
        let scheduler = ManualScheduler::default();
        let dispatcher = scheduler.dispatcher();
        let seen = recorder(&dispatcher);
        for event in 1..=5 {
            dispatcher.post(event);
        }
        assert_eq!(scheduler.pending(), 1);
        scheduler.run_all();
        assert_eq!(*seen.borrow(), vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn events_posted_while_handling_run_in_the_same_drain_after_the_queue() {
        let scheduler = ManualScheduler::default();
        let dispatcher = scheduler.dispatcher();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&seen);
        let poster = dispatcher.clone();
        let tasks = Rc::clone(&scheduler.tasks);
        dispatcher.set_handler(move |event: u32| {
            sink.borrow_mut().push(event);
            if event < 3 {
                poster.post(event * 10);
            }
            assert!(tasks.borrow().is_empty(), "no extra drain while draining");
        });
        dispatcher.post(1);
        dispatcher.post(2);
        scheduler.run_all();
        assert_eq!(*seen.borrow(), vec![1, 2, 10, 20]);
    }

    #[test]
    fn a_new_drain_is_scheduled_after_the_previous_one_finished() {
        let scheduler = ManualScheduler::default();
        let dispatcher = scheduler.dispatcher();
        let seen = recorder(&dispatcher);
        dispatcher.post(1);
        scheduler.run_all();
        dispatcher.post(2);
        assert_eq!(scheduler.pending(), 1);
        scheduler.run_all();
        assert_eq!(*seen.borrow(), vec![1, 2]);
    }

    #[test]
    fn a_dropped_dispatcher_ignores_its_scheduled_drain() {
        let scheduler = ManualScheduler::default();
        let dispatcher = scheduler.dispatcher();
        let seen = recorder(&dispatcher);
        dispatcher.post(1);
        drop(dispatcher);
        scheduler.run_all();
        assert!(seen.borrow().is_empty());
    }

    #[test]
    fn flushing_runs_everything_queued_right_away_in_order() {
        let scheduler = ManualScheduler::default();
        let dispatcher = scheduler.dispatcher();
        let seen = recorder(&dispatcher);
        dispatcher.post(1);
        dispatcher.post(2);
        dispatcher.flush();
        assert_eq!(*seen.borrow(), vec![1, 2]);
        scheduler.run_all();
        assert_eq!(
            *seen.borrow(),
            vec![1, 2],
            "the scheduled drain finds nothing left"
        );
    }

    #[test]
    fn events_posted_after_a_flush_are_still_delivered() {
        let scheduler = ManualScheduler::default();
        let dispatcher = scheduler.dispatcher();
        let seen = recorder(&dispatcher);
        dispatcher.post(1);
        dispatcher.flush();
        dispatcher.post(2);
        scheduler.run_all();
        assert_eq!(*seen.borrow(), vec![1, 2]);
    }

    #[test]
    fn a_flush_requested_while_handling_leaves_the_work_to_the_running_drain() {
        let scheduler = ManualScheduler::default();
        let dispatcher = scheduler.dispatcher();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&seen);
        let inner = dispatcher.clone();
        dispatcher.set_handler(move |event: u32| {
            sink.borrow_mut().push(event);
            if event == 1 {
                inner.post(2);
                inner.flush();
                assert_eq!(*sink.borrow(), vec![1], "no re-entrant handling");
            }
        });
        dispatcher.post(1);
        scheduler.run_all();
        assert_eq!(*seen.borrow(), vec![1, 2]);
    }

    #[test]
    fn flushing_an_empty_dispatcher_does_nothing() {
        let scheduler = ManualScheduler::default();
        let dispatcher = scheduler.dispatcher();
        let seen = recorder(&dispatcher);
        dispatcher.flush();
        assert!(seen.borrow().is_empty());
        dispatcher.post(7);
        assert_eq!(scheduler.pending(), 1);
        scheduler.run_all();
        assert_eq!(*seen.borrow(), vec![7]);
    }

    #[test]
    fn events_without_a_handler_are_discarded() {
        let scheduler = ManualScheduler::default();
        let dispatcher = scheduler.dispatcher();
        dispatcher.post(1);
        scheduler.run_all();
        let seen = recorder(&dispatcher);
        dispatcher.post(2);
        scheduler.run_all();
        assert_eq!(*seen.borrow(), vec![2]);
    }
}
