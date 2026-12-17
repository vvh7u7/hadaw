use rtrb::{Consumer, Producer, RingBuffer};

pub const SCOPE_BUFFER_SIZE: usize = 2048;

pub struct ScopeProducer {
    tx: Producer<f32>,
}

pub struct ScopeConsumer {
    rx: Consumer<f32>,
}

pub fn create_scope_buffer() -> (ScopeProducer, ScopeConsumer) {
    let (tx, rx) = RingBuffer::new(SCOPE_BUFFER_SIZE);

    (
        ScopeProducer { tx },
        ScopeConsumer { rx },
    )
}

impl ScopeProducer {
    #[inline]
    pub fn push(&mut self, sample: f32) {
        let _ = self.tx.push(sample);
    }
}

impl ScopeConsumer {
    pub fn read_samples(&mut self, output: &mut [f32]) -> usize {
        let mut count = 0;

        for slot in output.iter_mut() {
            match self.rx.pop() {
                Ok(sample) => {
                    *slot = sample;
                    count += 1;
                }
                Err(_) => break,
            }
        }

        count
    }
}
