import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;

public class Dump {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try (var out = new java.io.PrintWriter(args[0], "UTF-8")) {
            out.println("protocol " + SharedConstants.getCurrentVersion().protocolVersion());
            for (BlockState state : Block.BLOCK_STATE_REGISTRY) {
                var shape = state.getCollisionShape(EmptyBlockGetter.INSTANCE, BlockPos.ZERO);
                double height = shape.isEmpty() ? 0 : shape.max(Direction.Axis.Y);
                out.println("block " + Block.BLOCK_STATE_REGISTRY.getId(state) + " "
                        + BuiltInRegistries.BLOCK.getKey(state.getBlock()).getPath() + " " + height);
            }
            for (EntityType<?> type : BuiltInRegistries.ENTITY_TYPE) {
                out.println("entity " + BuiltInRegistries.ENTITY_TYPE.getId(type) + " "
                        + BuiltInRegistries.ENTITY_TYPE.getKey(type).getPath() + " " + type.getCategory().getName());
            }
        }
    }
}
