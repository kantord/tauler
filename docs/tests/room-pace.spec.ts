import { test, expect } from '@playwright/test'
import { MAX_BATCH, nextBatch } from '../src/components/site/room/pace'

// How many samples the room traces per frame: as many as the GPU keeps up
// with, starting from one so that the first image shows soon.

test.describe('room pace', () => {
  test.beforeEach(() => {
    test.skip(
      test.info().project.name !== 'desktop',
      'no page, one run is enough',
    )
  })

  test('an image starts with one sample, whatever came before', () => {
    expect(nextBatch(1, null)).toBe(1)
    expect(nextBatch(MAX_BATCH, null)).toBe(1)
  })

  test('fast frames double the batch, up to the maximum', () => {
    expect(MAX_BATCH).toBe(4)
    expect(nextBatch(1, 19)).toBe(2)
    expect(nextBatch(2, 19)).toBe(4)
    expect(nextBatch(3, 19)).toBe(MAX_BATCH)
    expect(nextBatch(MAX_BATCH, 19)).toBe(MAX_BATCH)
  })

  test('slow frames halve the batch, to a whole number of at least one', () => {
    expect(nextBatch(4, 35)).toBe(2)
    expect([1, 2]).toContain(nextBatch(3, 35))
    expect(nextBatch(1, 35)).toBe(1)
  })

  test('frames from 20 to 34 ms keep the batch', () => {
    expect(nextBatch(2, 20)).toBe(2)
    expect(nextBatch(2, 34)).toBe(2)
  })
})
