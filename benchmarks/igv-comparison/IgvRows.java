import htsjdk.samtools.*;
import java.io.File;
import java.lang.reflect.*;
import java.util.*;
import org.broad.igv.sam.*;

/** The rows IGV's own packer gives the reads IGV would load for a view. Args: bam chr viewStart viewEnd (0-based, half-open). */
public class IgvRows {
    public static void main(String[] a) throws Exception {
        String bam = a[0], chr = a[1];
        int start = Integer.parseInt(a[2]), end = Integer.parseInt(a[3]);
        // AlignmentDataManager.load, with SAM.MAX_VISIBLE_RANGE = 30 kb.
        int windowSize = Math.min(4 * (end - start), 30 * 1000);
        int center = start + (end - start) / 2;
        int expand = Math.max(end - start, windowSize / 2);
        int adjustedStart = Math.max(0, Math.min(start, center - expand));
        int adjustedEnd = Math.max(end, center + expand);
        System.err.println("loaded " + adjustedStart + " " + adjustedEnd);
        List<Alignment> list = new ArrayList<>();
        try (SamReader reader = SamReaderFactory.makeDefault().validationStringency(ValidationStringency.SILENT).open(new File(bam))) {
            // BAMReader.query: reader.query(sequence, start + 1, end, contained = false).
            SAMRecordIterator it = reader.query(chr, adjustedStart + 1, adjustedEnd, false);
            while (it.hasNext()) {
                SAMRecord r = it.next();
                // AlignmentTileLoader's default filters: mapped, not duplicate, not vendor-failed.
                if (r.getReadUnmappedFlag() || r.getDuplicateReadFlag() || r.getReadFailsVendorQualityCheckFlag()) continue;
                list.add(new SAMAlignment(r));
            }
            it.close();
        }
        Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        sun.misc.Unsafe unsafe = (sun.misc.Unsafe) uf.get(null);
        Object options = unsafe.allocateInstance(Class.forName("org.broad.igv.sam.AlignmentTrack$RenderOptions"));
        Method pack = AlignmentPacker.class.getDeclaredMethod("packDense", List.class, options.getClass(), List.class);
        pack.setAccessible(true);
        List<Row> rows = new ArrayList<>();
        pack.invoke(new AlignmentPacker(), list, options, rows);
        System.out.println("name\tflag\tstart\tend\trow");
        for (int i = 0; i < rows.size(); i++) {
            for (Alignment al : rows.get(i).getAlignments()) {
                SAMAlignment s = (SAMAlignment) al;
                System.out.println(s.getReadName() + "\t" + s.getRecord().getFlags() + "\t" + (s.getStart() + 1) + "\t" + s.getEnd() + "\t" + i);
            }
        }
    }
}
